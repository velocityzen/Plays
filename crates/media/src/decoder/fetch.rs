//! A small file read over the network as FFmpeg reads a stream: through
//! its protocols, with the same options, stopping when told to.

use std::ffi::{CStr, CString, c_int, c_void};
use std::ptr;

use anyhow::Result;
use ffmpeg_next::{self as ffmpeg, Dictionary, ffi};

/// A file read whole.
pub struct Fetched {
    pub body: Vec<u8>,
    /// Where it came from, after any redirects.
    pub location: String,
}

/// Read `url` whole, opened with `options`; `None` if it holds more than
/// `limit` bytes. Gives up once `stop` says so.
pub fn fetch(
    url: &str,
    options: Dictionary,
    limit: usize,
    stop: impl Fn() -> bool,
) -> Result<Option<Fetched>> {
    let mut connection = Connection::open(url.as_bytes(), options, stop)?;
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

/// An FFmpeg connection to a file that ends, closed when dropped, whose
/// reads give up once the closure it keeps says so.
///
/// Where its server said how long the file is, FFmpeg connects again if it
/// breaks off, as `ffmpeg_safe::network_options` has it. Where it said no
/// length, FFmpeg takes any end for a break and reads the file again from
/// its start, for ever, so there the file ends where its server ends it.
pub struct Connection<S> {
    context: *mut ffi::AVIOContext,
    /// Whether its server said how long it is.
    sized: bool,
    /// What its reads give up by: boxed, so that it stays where FFmpeg
    /// points to it.
    _stop: Box<S>,
}

// SAFETY: one thread at a time reads a connection, and its closure goes
// with it, which is `Send`.
unsafe impl<S: Send> Send for Connection<S> {}

impl<S: Fn() -> bool> Connection<S> {
    /// A connection to `url`, opened with `options`, and the certificate
    /// pinned to it, if one is; its reads give up once `stop` says so. Its
    /// bytes are FFmpeg's to read, as the path of a file in it needn't be
    /// UTF-8.
    pub fn open(url: &[u8], mut options: Dictionary, stop: S) -> Result<Self, ffmpeg::Error> {
        if url.starts_with(b"crypto") {
            // What it decrypts goes on from what it read, not from the
            // start, and can't be told once it's open.
            options.set("reconnect_streamed", "0");
        }
        ffmpeg_safe::pin_connection(url, &mut options)?;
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
    /// Read what comes next into `buffer`: none at the end.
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

    /// All it holds from here on; `None` if that is more than `limit`
    /// bytes.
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

    /// How many bytes it holds, when the protocol says.
    pub fn size(&self) -> Option<u64> {
        // SAFETY: the connection is open.
        u64::try_from(unsafe { ffi::avio_size(self.context) }).ok()
    }

    /// Where what it read came from, after any redirects, when the
    /// protocol says.
    pub fn location(&self) -> Option<String> {
        self.option(c"location")
    }

    /// The content type its server gave what it reads, when the protocol
    /// says.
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
