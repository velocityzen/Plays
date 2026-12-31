//! A connection that gives the bytes of a file on the network, as FFmpeg
//! reads them for a stream.

use std::ffi::{CStr, CString, c_int, c_void};
use std::ptr;

use ffmpeg_next::util::error::EIO;
use ffmpeg_next::{Dictionary, Error, ffi};

use crate::pinned::Pinned;

/// The option of HTTP that says whether FFmpeg connects again after a response
/// ends before the file does, or before it is known to.
pub(crate) const RECONNECT: &CStr = c"reconnect";

/// FFmpeg's interrupt callback: whether to stop, as the closure `opaque`
/// points to says.
unsafe extern "C" fn stopped<S: Fn() -> bool>(opaque: *mut c_void) -> c_int {
    // SAFETY: `opaque` is the closure `Connection::open` boxed and gave
    // FFmpeg with this callback, alive until the connection is closed.
    let stop = unsafe { &*opaque.cast::<S>() };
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
pub struct Connection<S> {
    context: *mut ffi::AVIOContext,
    /// Whether its server said how long it is.
    sized: bool,
    /// The certificate of its server, read again as FFmpeg connects again.
    _pinned: Option<Pinned>,
    /// What its reads give up by: boxed, so that it stays where FFmpeg
    /// points to it.
    _stop: Box<S>,
}

// SAFETY: one thread at a time reads a connection, and its closure goes
// with it, which is `Send`.
unsafe impl<S: Send> Send for Connection<S> {}

impl<S: Fn() -> bool> Connection<S> {
    /// Connects to `url` with the FFmpeg options `options`.
    ///
    /// To read only a part of a file over HTTP, set the options `offset` and
    /// `end_offset`.
    ///
    /// If there is a `certificate`, in PEM format, the server must prove its
    /// identity with it. The address is given as bytes, because the path of a
    /// file is not always valid UTF-8. Reads end early when `stop` returns
    /// `true`.
    ///
    /// # Errors
    ///
    /// Returns an error if the connection fails, if the certificate cannot be
    /// written, or if `stop` ends the attempt.
    pub fn open(
        url: &[u8],
        certificate: Option<&str>,
        mut options: Dictionary,
        stop: S,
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
        let stop = Box::new(stop);
        let interrupt = ffi::AVIOInterruptCB {
            callback: Some(stopped::<S>),
            opaque: (&raw const *stop).cast_mut().cast(),
        };
        let address = CString::new(url).map_err(|_| Error::InvalidData)?;
        let mut context = ptr::null_mut();
        // SAFETY: ffmpeg-next hands over the dictionary it owns.
        let mut options = unsafe { options.disown() };
        // SAFETY: the address and the interrupt callback outlive the call,
        // and the closure the callback reads outlives the connection: it is
        // closed when dropped, before the closure is.
        let opened = unsafe {
            ffi::avio_open2(
                &raw mut context,
                address.as_ptr(),
                ffi::AVIO_FLAG_READ,
                &raw const interrupt,
                &raw mut options,
            )
        };
        // SAFETY: what FFmpeg left of the options is ours to free.
        drop(unsafe { Dictionary::own(options) });
        if opened < 0 {
            return Err(Error::from(opened));
        }
        let mut connection = Self {
            context,
            sized: true,
            _pinned: pinned,
            _stop: stop,
        };
        connection.sized = connection.size().is_some();
        // SAFETY: the connection is open.
        unsafe {
            if !goes_on(context) {
                set_option(context, RECONNECT, c"0");
            }
        }
        Ok(connection)
    }
}

impl<S> Connection<S> {
    /// Reads the next bytes into `buffer`, and returns their number. The
    /// number is 0 at the end of the file.
    ///
    /// # Errors
    ///
    /// Returns an error if the read fails, or if the `stop` function of the
    /// connection ends it.
    pub fn read(&mut self, buffer: &mut [u8]) -> Result<usize, Error> {
        let length = c_int::try_from(buffer.len()).unwrap_or(c_int::MAX);
        // SAFETY: the connection is open, and `buffer` holds as many bytes as
        // FFmpeg is told it may write.
        let read = unsafe { ffi::avio_read(self.context, buffer.as_mut_ptr(), length) };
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
    pub fn read_all(&mut self, limit: usize) -> Result<Option<Vec<u8>>, Error> {
        let mut body = Vec::new();
        let mut chunk = [0u8; 16 * 1024];
        loop {
            let read = self.read(&mut chunk)?;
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

impl<S> Drop for Connection<S> {
    fn drop(&mut self) {
        // SAFETY: the connection, if it opened, is closed once, here, before
        // the closure its callback reads is dropped; FFmpeg takes a null one
        // as already closed.
        unsafe { ffi::avio_closep(&raw mut self.context) };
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
