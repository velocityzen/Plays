//! Certificates for servers that no certificate authority has signed.
//!
//! The caller gives the certificate of a server together with the URL. The
//! connection to that URL then accepts only this certificate. Connections to
//! other URLs do not change.
//!
//! FFmpeg reads the certificate from a file. The connection to that URL can
//! therefore also use the protocol `file`, but the addresses that its stream
//! refers to cannot.

use std::ffi::{CStr, CString, c_char, c_int};
use std::hash::{BuildHasher, RandomState};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{fs, io, ptr};

use ffmpeg_next::format::context::Input;
use ffmpeg_next::util::error::{EINVAL, EIO};
use ffmpeg_next::util::interrupt;
use ffmpeg_next::{Dictionary, Error, ffi};

use crate::input::{NETWORK_PROTOCOLS, is_stopped, network_options, new_context, open_context};
use crate::serving::Open;

/// The option FFmpeg takes the certificate's file by.
const CERTIFICATE: &CStr = c"ca_file";
/// The option that says what a connection may use.
const WHITELIST: &CStr = c"protocol_whitelist";

/// The certificate of a server, in a file that FFmpeg can read.
///
/// The file is deleted when the value is dropped. A connection that uses the
/// file cannot connect again after that, so keep the value as long as the
/// connection.
#[derive(Debug)]
#[must_use = "the file is deleted when this is dropped"]
pub struct Pinned {
    /// The folder of the file, open to this user alone.
    folder: PathBuf,
    file: CString,
}

impl Pinned {
    /// Writes `certificate`, in PEM format, to a file that only this user can
    /// read.
    ///
    /// This writes to the disk. Do not call it on the UI thread.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be written.
    pub fn new(certificate: &str) -> Result<Self, Error> {
        Self::within(&std::env::temp_dir(), certificate).map_err(|err| {
            log::error!("can't keep a server's certificate: {err}");
            Error::Other {
                errno: err.raw_os_error().unwrap_or(EIO),
            }
        })
    }

    /// `certificate` in a file in a new folder in `parent`.
    fn within(parent: &Path, certificate: &str) -> io::Result<Self> {
        let name = format!("plays-certificate-{:016x}", RandomState::new().hash_one(0));
        let folder = parent.join(name);
        let file = folder.join("server.pem");
        let named = CString::new(file.as_os_str().as_bytes())?;
        // One there already, or a link, is another user's, and an error.
        fs::DirBuilder::new().mode(0o700).create(&folder)?;
        // From here on the folder is deleted, also if the file isn't written.
        let pinned = Self {
            folder,
            file: named,
        };
        fs::write(file, certificate)?;
        Ok(pinned)
    }

    /// Adds the certificate to the `options` of one connection to its server.
    ///
    /// Use the options only for that connection. Do not use them to open a
    /// stream, because they let the addresses in the stream reach local files.
    ///
    /// # Errors
    ///
    /// Returns an error if FFmpeg has no memory for the options.
    pub fn add_to(&self, options: &mut Dictionary<'_>) -> Result<(), Error> {
        let taken = std::mem::replace(options, Dictionary::new());
        // SAFETY: ffmpeg-next hands over the dictionary it owns, and takes
        // back what FFmpeg makes of it. What a connection may use is an entry
        // of it, read before it changes.
        unsafe {
            let mut dictionary = taken.disown();
            let reached = ffi::av_dict_get(dictionary, WHITELIST.as_ptr(), ptr::null(), 0);
            let reached = reached
                .as_ref()
                .map_or(ptr::null(), |entry| entry.value.cast_const());
            let added = self.add(&raw mut dictionary, reached);
            *options = Dictionary::own(dictionary);
            added
        }
    }

    /// Add the certificate to `options`, for a connection that may use
    /// what `reached` lists, all a network stream may where it's null.
    ///
    /// # Safety
    /// `options` points to null or to a dictionary, and `reached` is null or
    /// a nul-terminated string, which may be of that dictionary.
    unsafe fn add(
        &self,
        options: *mut *mut ffi::AVDictionary,
        reached: *const c_char,
    ) -> Result<(), Error> {
        let mut reached = match reached.is_null() {
            true => NETWORK_PROTOCOLS.as_bytes().to_vec(),
            // SAFETY: as the caller promises.
            false => unsafe { CStr::from_ptr(reached) }.to_bytes().to_vec(),
        };
        reached.extend(b",file");
        let reached = CString::new(reached).map_err(|_| Error::Other { errno: EINVAL })?;
        for (key, value) in [(CERTIFICATE, &self.file), (WHITELIST, &reached)] {
            // SAFETY: as the caller promises, and FFmpeg copies both strings.
            let set = unsafe { ffi::av_dict_set(options, key.as_ptr(), value.as_ptr(), 0) };
            if set < 0 {
                return Err(Error::from(set));
            }
        }
        Ok(())
    }

    /// Open `url` for `context`, as FFmpeg's own open of what an input reads
    /// does, taking the certificate alone.
    ///
    /// # Safety
    /// As FFmpeg calls an input's open.
    unsafe fn open(
        &self,
        context: *mut ffi::AVFormatContext,
        connection: *mut *mut ffi::AVIOContext,
        url: *const c_char,
        flags: c_int,
        options: *mut *mut ffi::AVDictionary,
    ) -> c_int {
        let mut own = ptr::null_mut();
        let options = if options.is_null() {
            &raw mut own
        } else {
            options
        };
        // SAFETY: as FFmpeg calls this: the context is valid, the address
        // nul-terminated and the options a dictionary's or null. What's
        // left of our own options is freed once.
        unsafe {
            let opened = match self.add(options, (*context).protocol_whitelist) {
                Ok(()) => ffi::avio_open2(
                    connection,
                    url,
                    flags,
                    &raw const (*context).interrupt_callback,
                    options,
                ),
                Err(err) => err.into(),
            };
            ffi::av_dict_free(&raw mut own);
            opened
        }
    }
}

/// Its file goes with it.
impl Drop for Pinned {
    fn drop(&mut self) {
        if let Err(err) = fs::remove_dir_all(&self.folder) {
            log::warn!("can't delete {}: {err}", self.folder.display());
        }
    }
}

/// The certificate of the server at one address, and how an input opens the
/// others.
struct PinnedAddress {
    address: CString,
    pinned: Pinned,
    /// FFmpeg's open, as the input had it.
    open: Open,
}

/// Open the network stream at `address`, whose server proves itself with
/// `certificate`; FFmpeg opens the other addresses its stream refers to as
/// ever.
pub(crate) fn input_pinned(
    address: &CStr,
    certificate: &str,
    mut interrupt: impl FnMut() -> bool + Send + 'static,
) -> Result<Input, Error> {
    let pinned = Pinned::new(certificate)?;
    let mut options = network_options();
    // They work only with connections that FFmpeg opened itself.
    options.set("http_persistent", "0");
    options.set("http_multiple", "0");
    let context = new_context()?;
    // SAFETY: the context was just made, with FFmpeg's own open.
    let Some(open) = (unsafe { (*context).io_open }) else {
        // SAFETY: nothing else has the context.
        unsafe { ffi::avformat_free_context(context) };
        return Err(Error::Bug);
    };
    let pinned = Arc::new(PinnedAddress {
        address: address.to_owned(),
        pinned,
        open,
    });
    let opaque = Arc::as_ptr(&pinned).cast_mut().cast();
    // The input drops this closure after it's closed, and the certificate
    // with it.
    let stops = interrupt::new(Box::new(move || {
        let _kept = &pinned;
        interrupt()
    }));
    // SAFETY: the context is ours. `opaque` is ours to set, and points to what
    // the closure keeps, which outlives the context. The open stands in for
    // FFmpeg's, which it calls.
    unsafe {
        (*context).opaque = opaque;
        (*context).io_open = Some(open_pinned);
        let context = open_context(context, address, options, stops.interrupt)?;
        Ok(Input::wrap_with_interrupt(context, stops.guard))
    }
}

/// The open an input of `input_pinned` makes: with its certificate for the one
/// address, else FFmpeg's own open.
unsafe extern "C" fn open_pinned(
    context: *mut ffi::AVFormatContext,
    connection: *mut *mut ffi::AVIOContext,
    url: *const c_char,
    flags: c_int,
    options: *mut *mut ffi::AVDictionary,
) -> c_int {
    // SAFETY: FFmpeg gives the context it opens something for. Only an input
    // of `input_pinned` has this open, and its `opaque` points to what it
    // keeps, which nothing changes. The address is null or nul-terminated, and
    // FFmpeg's own open is called as FFmpeg called this.
    unsafe {
        // Told to stop, an open fails, as FFmpeg's own do.
        if is_stopped(context) {
            return ffi::AVERROR_EXIT;
        }
        let at = &*(*context).opaque.cast_const().cast::<PinnedAddress>();
        if !url.is_null() && CStr::from_ptr(url) == &*at.address {
            at.pinned.open(context, connection, url, flags, options)
        } else {
            (at.open)(context, connection, url, flags, options)
        }
    }
}

#[cfg(test)]
#[path = "tests/pinned.rs"]
mod tests;
