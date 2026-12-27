//! Certificates for servers that no certificate authority has signed.
//!
//! A certificate is pinned to one URL. A connection to that URL accepts only
//! this certificate. Connections to other URLs do not change.
//!
//! FFmpeg reads the certificate from a file. The connection to that URL can
//! therefore also use the protocol `file`, but the addresses that its stream
//! refers to cannot.

use std::ffi::{CStr, CString, c_char, c_int};
use std::hash::{BuildHasher, RandomState};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::{fs, io, ptr};

use ffmpeg_next::util::error::{EINVAL, EIO};
use ffmpeg_next::{Dictionary, Error, ffi};

use crate::input::NETWORK_PROTOCOLS;

/// The certificates pinned now, the last pinned last.
static PINS: Mutex<Vec<Arc<Pin>>> = Mutex::new(Vec::new());

/// The option FFmpeg takes the certificate's file by.
const CERTIFICATE: &CStr = c"ca_file";
/// The option that says what a connection may use.
const WHITELIST: &CStr = c"protocol_whitelist";

/// A certificate that is pinned to a URL as long as this value exists.
///
/// When the value is dropped, the file with the certificate is deleted.
/// Streams that are open at that time cannot connect again. If a URL has
/// several pinned certificates, the newest one applies.
#[derive(Debug)]
#[must_use = "it's pinned only while this is held"]
pub struct Pinned(Arc<Pin>);

#[derive(Debug)]
pub(crate) struct Pin {
    url: String,
    /// The certificate, as PEM.
    certificate: String,
    /// The folder of the certificate's file, once something opened the URL.
    folder: Mutex<Option<PathBuf>>,
}

impl Pinned {
    /// Pins `certificate`, in PEM format, to the server at `url`.
    ///
    /// It applies only to an address that is exactly the same text as `url`.
    pub fn new(url: impl Into<String>, certificate: impl Into<String>) -> Self {
        let pin = Arc::new(Pin {
            url: url.into(),
            certificate: certificate.into(),
            folder: Mutex::new(None),
        });
        locked(&PINS).push(Arc::clone(&pin));
        Self(pin)
    }
}

impl Drop for Pinned {
    fn drop(&mut self) {
        locked(&PINS).retain(|pin| !Arc::ptr_eq(pin, &self.0));
    }
}

/// What's pinned to `url`, if anything is.
pub(crate) fn pinned(url: &[u8]) -> Option<Arc<Pin>> {
    let pins = locked(&PINS);
    let pin = pins.iter().rfind(|pin| pin.url.as_bytes() == url)?;
    Some(Arc::clone(pin))
}

/// Adds the certificate that is pinned to `url` to the `options` of one
/// connection. If there is none, the options do not change.
///
/// Use the options only for a single connection to `url`. Do not use them to
/// open a stream, because they let the addresses in the stream reach local
/// files.
///
/// # Errors
///
/// Returns an error if the file for the certificate cannot be written, or if
/// FFmpeg has no memory for the options.
pub fn pin_connection(url: &[u8], options: &mut Dictionary<'_>) -> Result<(), Error> {
    let Some(pin) = pinned(url) else {
        return Ok(());
    };
    let taken = std::mem::replace(options, Dictionary::new());
    // SAFETY: ffmpeg-next hands over the dictionary it owns, and takes back
    // what FFmpeg makes of it. What a connection may use is an entry of it,
    // read before it changes.
    unsafe {
        let mut dictionary = taken.disown();
        let reached = ffi::av_dict_get(dictionary, WHITELIST.as_ptr(), ptr::null(), 0);
        let reached = reached
            .as_ref()
            .map_or(ptr::null(), |entry| entry.value.cast_const());
        let added = pin.add_to(&raw mut dictionary, reached);
        *options = Dictionary::own(dictionary);
        added
    }
}

impl Pin {
    /// Add the certificate to `options`, for a connection that may use
    /// what `reached` lists, all a network stream may where it's null.
    ///
    /// # Safety
    /// `options` points to null or to a dictionary, and `reached` is null or
    /// a nul-terminated string, which may be of that dictionary.
    unsafe fn add_to(
        &self,
        options: *mut *mut ffi::AVDictionary,
        reached: *const c_char,
    ) -> Result<(), Error> {
        let file = self.file().map_err(|err| {
            log::error!("can't keep a server's certificate: {err}");
            Error::Other {
                errno: err.raw_os_error().unwrap_or(EIO),
            }
        })?;
        let mut reached = match reached.is_null() {
            true => NETWORK_PROTOCOLS.as_bytes().to_vec(),
            // SAFETY: as the caller promises.
            false => unsafe { CStr::from_ptr(reached) }.to_bytes().to_vec(),
        };
        reached.extend(b",file");
        let reached = CString::new(reached).map_err(|_| Error::Other { errno: EINVAL })?;
        for (key, value) in [(CERTIFICATE, &file), (WHITELIST, &reached)] {
            // SAFETY: as the caller promises, and FFmpeg copies both strings.
            let set = unsafe { ffi::av_dict_set(options, key.as_ptr(), value.as_ptr(), 0) };
            if set < 0 {
                return Err(Error::from(set));
            }
        }
        Ok(())
    }

    /// The certificate's file, written the first time, in a folder open to
    /// this user alone.
    fn file(&self) -> io::Result<CString> {
        let mut folder = locked(&self.folder);
        let file = |folder: &Path| folder.join("server.pem");
        if folder.is_none() {
            let name = format!("plays-certificate-{:016x}", RandomState::new().hash_one(0));
            let made = std::env::temp_dir().join(name);
            // One there already, or a link, is another user's, and an error.
            fs::DirBuilder::new().mode(0o700).create(&made)?;
            let made = folder.insert(made);
            fs::write(file(made), &self.certificate)?;
        }
        let folder = folder.as_deref().unwrap_or(Path::new(""));
        CString::new(file(folder).as_os_str().as_bytes()).map_err(io::Error::from)
    }

    /// Open `url` for `context`, as FFmpeg's own open of what an input reads
    /// does, taking the certificate alone.
    ///
    /// # Safety
    /// As FFmpeg calls an input's open.
    pub(crate) unsafe fn open(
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
            let opened = match self.add_to(options, (*context).protocol_whitelist) {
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
impl Drop for Pin {
    fn drop(&mut self) {
        let folder = self
            .folder
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(folder) = folder.take()
            && let Err(err) = fs::remove_dir_all(&folder)
        {
            log::warn!("can't delete {}: {err}", folder.display());
        }
    }
}

/// `mutex` locked, also after a panic of another holder.
fn locked<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
#[path = "tests/pinned.rs"]
mod tests;
