//! A connection that gives the bytes of a file on the network, as FFmpeg
//! reads them for a stream.

use std::cell::Cell;
use std::ffi::{CStr, CString, c_int, c_void};
use std::ptr::{self, NonNull};

use ffmpeg_next::util::error::EIO;
use ffmpeg_next::{Dictionary, Error, ffi};

use crate::pinned::Pinned;

/// The option of HTTP that says whether FFmpeg connects again after a response
/// ends before the file does, or before it is known to.
pub(crate) const RECONNECT: &CStr = c"reconnect";

/// What the call that runs now gives up by: the address of a
/// `&dyn Fn() -> bool` of that call, or null where none runs.
type Asked = Cell<*const c_void>;

/// FFmpeg's interrupt callback: whether to stop, as the call that runs now
/// says. Closing a connection, nothing says to.
unsafe extern "C" fn stopped(opaque: *mut c_void) -> c_int {
    // SAFETY: `opaque` is the place `Connection::open` made and gave FFmpeg
    // with this callback, alive until the connection is closed.
    let asked = unsafe { &*opaque.cast::<Asked>() }.get();
    if asked.is_null() {
        return 0;
    }
    // SAFETY: `Connection::giving_up_by` put it there, and takes it away
    // before its call ends. FFmpeg asks on the thread of that call: of its
    // protocols, `async` alone asks from a thread of its own, and no list of
    // protocols here has it.
    let stop = unsafe { *asked.cast::<&dyn Fn() -> bool>() };
    c_int::from(stop())
}

/// A connection to a file that has an end, read through FFmpeg.
///
/// The connection closes when the value is dropped.
///
/// If the server gives the length of the file, FFmpeg connects again after an
/// interruption. If the server gives no length, FFmpeg cannot tell the end
/// from an interruption, and reads the file again and again. For such a file,
/// the connection therefore ends where the server ends it.
///
/// Each call that can wait for the network takes a function `stop`. The call
/// ends early when `stop` returns `true`. After a read that failed or ended
/// early, the connection reads no further.
pub struct Connection {
    context: *mut ffi::AVIOContext,
    /// Whether its server said how long it is.
    sized: bool,
    /// The certificate of its server, read again as FFmpeg connects again.
    _pinned: Option<Pinned>,
    /// At a place of its own, as FFmpeg points to it. Ours to free.
    asked: NonNull<Asked>,
}

// SAFETY: one thread at a time uses a connection, and what its calls give up
// by is there only while one runs.
unsafe impl Send for Connection {}

impl Connection {
    /// Connects to `url` with the FFmpeg options `options`.
    ///
    /// To read only a part of a file over HTTP, set the options `offset` and
    /// `end_offset`.
    ///
    /// If there is a `certificate`, in PEM format, the server must prove its
    /// identity with it. The address is given as bytes, because the path of a
    /// file is not always valid UTF-8.
    ///
    /// # Errors
    ///
    /// Returns an error if the connection fails, if the certificate cannot be
    /// written, or if `stop` ends the attempt.
    pub fn open(
        url: &[u8],
        certificate: Option<&str>,
        mut options: Dictionary,
        stop: &dyn Fn() -> bool,
    ) -> Result<Self, Error> {
        if url.starts_with(b"crypto") {
            // What it decrypts goes on from what it read, not from the
            // start, and can't be told once it's open.
            options.set("reconnect_streamed", "0");
        }
        let pinned = certificate.map(Pinned::new).transpose()?;
        if let Some(pinned) = &pinned {
            pinned.add_to(&mut options)?;
        }
        let address = CString::new(url).map_err(|_| Error::InvalidData)?;
        let asked = Box::new(Asked::new(ptr::null()));
        let mut connection = Self {
            context: ptr::null_mut(),
            sized: true,
            _pinned: pinned,
            asked: NonNull::from(Box::leak(asked)),
        };
        let interrupt = ffi::AVIOInterruptCB {
            callback: Some(stopped),
            opaque: connection.asked.as_ptr().cast(),
        };
        // SAFETY: ffmpeg-next hands over the dictionary it owns.
        let mut options = unsafe { options.disown() };
        // SAFETY: the address and the interrupt callback outlive the call,
        // and the place the callback reads outlives the connection: it is
        // closed when dropped, before the place is freed.
        let opened = connection.giving_up_by(stop, |connection| unsafe {
            ffi::avio_open2(
                &raw mut connection.context,
                address.as_ptr(),
                ffi::AVIO_FLAG_READ,
                &raw const interrupt,
                &raw mut options,
            )
        });
        // SAFETY: what FFmpeg left of the options is ours to free.
        drop(unsafe { Dictionary::own(options) });
        if opened < 0 {
            return Err(Error::from(opened));
        }
        connection.sized = connection.size().is_some();
        // SAFETY: the connection is open.
        unsafe {
            if !goes_on(connection.context) {
                set_option(connection.context, RECONNECT, c"0");
            }
        }
        Ok(connection)
    }

    /// What `call` gives, FFmpeg giving up in it once `stop` says so.
    fn giving_up_by<T>(&mut self, stop: &dyn Fn() -> bool, call: impl FnOnce(&mut Self) -> T) -> T {
        let asked = self.asked;
        // SAFETY: the place lives as long as the connection.
        unsafe { asked.as_ref() }.set((&raw const stop).cast());
        let result = call(self);
        // SAFETY: as above, and `call` only borrowed the connection. What
        // FFmpeg calls back ends the process if it panics, so this is reached.
        unsafe { asked.as_ref() }.set(ptr::null());
        result
    }

    /// Reads the next bytes into `buffer`, and returns their number. The
    /// number is 0 at the end of the file.
    ///
    /// # Errors
    ///
    /// Returns an error if the read fails, or if `stop` ends it.
    pub fn read(&mut self, buffer: &mut [u8], stop: &dyn Fn() -> bool) -> Result<usize, Error> {
        let length = c_int::try_from(buffer.len()).unwrap_or(c_int::MAX);
        // SAFETY: the connection is open, and `buffer` holds as many bytes as
        // FFmpeg is told it may write.
        let read = self.giving_up_by(stop, |connection| unsafe {
            ffi::avio_read(connection.context, buffer.as_mut_ptr(), length)
        });
        match usize::try_from(read) {
            Ok(read) => Ok(read),
            Err(_) => match Error::from(read) {
                Error::Eof => Ok(0),
                // How FFmpeg says that one of no length ended.
                Error::Other { errno: EIO } if !self.sized => Ok(0),
                err => Err(err),
            },
        }
    }

    /// Reads the rest of the file. Returns `None` if it has more than `limit`
    /// bytes.
    ///
    /// # Errors
    ///
    /// Returns an error in the same cases as [`read`](Self::read).
    pub fn read_all(
        &mut self,
        limit: usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<Vec<u8>>, Error> {
        let mut body = Vec::new();
        let mut chunk = [0u8; 16 * 1024];
        loop {
            let read = self.read(&mut chunk, stop)?;
            if read == 0 {
                return Ok(Some(body));
            }
            body.extend_from_slice(&chunk[..read]);
            if body.len() > limit {
                return Ok(None);
            }
        }
    }

    /// Returns the size of the file in bytes, or `None` if the protocol does
    /// not give it.
    pub fn size(&self) -> Option<u64> {
        // SAFETY: the connection is open.
        u64::try_from(unsafe { ffi::avio_size(self.context) }).ok()
    }

    /// Returns the address of the file after all redirects, or `None` if the
    /// protocol does not give it.
    pub fn location(&self) -> Option<String> {
        // SAFETY: the connection is open.
        unsafe { option(self.context, c"location") }
    }

    /// Returns the content type that the server gives, or `None` if the
    /// protocol has none.
    pub fn mime_type(&self) -> Option<String> {
        // SAFETY: the connection is open.
        unsafe { option(self.context, c"mime_type") }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // SAFETY: the connection, if it opened, is closed once, here, before
        // the place its callback reads is freed, once too; FFmpeg takes a null
        // one as already closed.
        unsafe {
            ffi::avio_closep(&raw mut self.context);
            drop(Box::from_raw(self.asked.as_ptr()));
        }
    }
}

/// Whether `reader` reads a response that does not say how many bytes it has.
///
/// # Safety
/// `reader` is open, or null as for a format that opens its own connections.
pub(crate) unsafe fn is_unsized(reader: *mut ffi::AVIOContext) -> bool {
    // SAFETY: as the caller promises.
    !reader.is_null() && unsafe { ffi::avio_size(reader) } < 0
}

/// Whether FFmpeg, connecting again for `reader`, goes on from where it was:
/// not where the server does not say how many bytes there are, or sends them
/// only from the first.
///
/// # Safety
/// `reader` is open, or null as for a format that opens its own connections.
pub(crate) unsafe fn goes_on(reader: *mut ffi::AVIOContext) -> bool {
    // SAFETY: as the caller promises.
    reader.is_null() || unsafe { !is_unsized(reader) && (*reader).seekable != 0 }
}

/// Set the option `name` of the protocol that `context` reads to `value`, if
/// it has it.
///
/// # Safety
/// `context` is open.
pub(crate) unsafe fn set_option(context: *mut ffi::AVIOContext, name: &CStr, value: &CStr) {
    // SAFETY: as the caller promises; FFmpeg copies the value, and only says
    // so where no protocol has the option.
    unsafe {
        ffi::av_opt_set(
            context.cast(),
            name.as_ptr(),
            value.as_ptr(),
            ffi::AV_OPT_SEARCH_CHILDREN,
        );
    }
}

/// The value of the option `name` of the protocol that `context` reads, when
/// it has one.
///
/// # Safety
/// `context` is open.
pub(crate) unsafe fn option(context: *mut ffi::AVIOContext, name: &CStr) -> Option<String> {
    let mut value: *mut u8 = ptr::null_mut();
    // SAFETY: as the caller promises; FFmpeg puts a copy of the option's value
    // in `value`, for us to free.
    let found = unsafe {
        ffi::av_opt_get(
            context.cast(),
            name.as_ptr(),
            ffi::AV_OPT_SEARCH_CHILDREN,
            &raw mut value,
        )
    };
    if found < 0 || value.is_null() {
        return None;
    }
    // SAFETY: FFmpeg's copy is a nul-terminated string.
    let read = unsafe { CStr::from_ptr(value.cast()) }
        .to_string_lossy()
        .into_owned();
    // SAFETY: FFmpeg allocated it, and it's read.
    unsafe { ffi::av_free(value.cast()) };
    (!read.is_empty()).then_some(read)
}

#[cfg(test)]
#[path = "tests/connection.rs"]
mod tests;
