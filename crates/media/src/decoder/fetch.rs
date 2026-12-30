//! Reads a small file over the network with the protocols and options that
//! FFmpeg uses for a stream.

use std::ffi::{CStr, CString, c_int, c_void};
use std::ptr;

use anyhow::Result;
use ffmpeg_next::{self as ffmpeg, Dictionary, ffi};
use ffmpeg_safe::Pinned;

/// A file that was read completely.
pub struct Fetched {
    pub body: Vec<u8>,
    /// The address of the file after all redirects.
    pub location: String,
}

/// Reads the file at `url` completely, with the FFmpeg options `options`.
///
/// The `certificate` is that of [`Connection::open`]. Returns `None` if the file has more than `limit` bytes. The read ends early
/// when `stop` returns `true`.
///
/// # Errors
///
/// Returns an error if the file cannot be read, or if `stop` ends the read.
pub fn fetch(
    url: &str,
    certificate: Option<&str>,
    options: Dictionary,
    limit: usize,
    stop: impl Fn() -> bool,
) -> Result<Option<Fetched>> {
    let mut connection = Connection::open(url.as_bytes(), certificate, options, stop)?;
    let Some(body) = connection.read_all(limit)? else {
        return Ok(None);
    };
    let location = connection.location().unwrap_or_else(|| url.to_owned());
    Ok(Some(Fetched { body, location }))
}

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
    ) -> Result<Self, ffmpeg::Error> {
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
        let address = CString::new(url).map_err(|_| ffmpeg::Error::InvalidData)?;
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
            return Err(ffmpeg::Error::from(opened));
        }
        let mut connection = Self {
            context,
            sized: true,
            _pinned: pinned,
            _stop: stop,
        };
        if connection.size().is_none() {
            connection.sized = false;
            connection.set_option(c"reconnect", c"0");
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
    pub fn read(&mut self, buffer: &mut [u8]) -> Result<usize, ffmpeg::Error> {
        let length = c_int::try_from(buffer.len()).unwrap_or(c_int::MAX);
        // SAFETY: the connection is open, and `buffer` holds as many bytes as
        // FFmpeg is told it may write.
        let read = unsafe { ffi::avio_read(self.context, buffer.as_mut_ptr(), length) };
        match usize::try_from(read) {
            Ok(read) => Ok(read),
            Err(_) => match ffmpeg::Error::from(read) {
                ffmpeg::Error::Eof => Ok(0),
                // How FFmpeg says that one of no length ended.
                ffmpeg::Error::Other { errno: libc::EIO } if !self.sized => Ok(0),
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
    pub fn read_all(&mut self, limit: usize) -> Result<Option<Vec<u8>>, ffmpeg::Error> {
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
        self.option(c"location")
    }

    /// Returns the content type that the server gives, or `None` if the
    /// protocol has none.
    pub fn mime_type(&self) -> Option<String> {
        self.option(c"mime_type")
    }

    /// Set the protocol's option `name` to `value`, if it has it.
    fn set_option(&mut self, name: &CStr, value: &CStr) {
        // SAFETY: the connection is open; FFmpeg copies the value, and only
        // says so where no protocol has the option.
        unsafe {
            ffi::av_opt_set(
                self.context.cast(),
                name.as_ptr(),
                value.as_ptr(),
                ffi::AV_OPT_SEARCH_CHILDREN,
            );
        }
    }

    /// The value of the protocol's option `name`, when it has one.
    fn option(&self, name: &CStr) -> Option<String> {
        let mut value: *mut u8 = ptr::null_mut();
        // SAFETY: the connection is open; FFmpeg puts a copy of the
        // option's value in `value`, for us to free.
        let found = unsafe {
            ffi::av_opt_get(
                self.context.cast(),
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
}

impl<S> Drop for Connection<S> {
    fn drop(&mut self) {
        // SAFETY: the connection, if it opened, is closed once, here, before
        // the closure its callback reads is dropped; FFmpeg takes a null one
        // as already closed.
        unsafe { ffi::avio_closep(&raw mut self.context) };
    }
}

#[cfg(test)]
#[path = "tests/fetch.rs"]
pub(super) mod tests;
