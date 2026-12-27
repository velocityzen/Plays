//! The setup of FFmpeg, once in each process.

use std::sync::OnceLock;

use ffmpeg_next::{Error, ffi};

/// Sets up FFmpeg.
///
/// This registers the error messages of FFmpeg and starts its network and TLS
/// libraries. Call it before you open any media. Only the first call has an
/// effect. Later calls return the same result. The function does not change
/// the log level of FFmpeg.
///
/// # Errors
///
/// Returns an error if `ffmpeg-next` cannot start.
pub fn init() -> Result<(), Error> {
    static DONE: OnceLock<Result<(), Error>> = OnceLock::new();
    *DONE.get_or_init(|| {
        ffmpeg_next::init()?;
        // SAFETY: once in the process, before anything opens a stream, as
        // whatever opens one asks for this first.
        unsafe { ffi::avformat_network_init() };
        Ok(())
    })
}

#[cfg(test)]
#[path = "tests/init.rs"]
mod tests;
