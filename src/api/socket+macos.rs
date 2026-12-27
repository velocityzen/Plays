//! The parts of the socket that are specific to macOS.

use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

/// Returns `None`. On macOS, the socket goes in the config folder of the app.
pub fn runtime_dir() -> Option<PathBuf> {
    None
}

/// Returns the id of the user that the process at the other end of `stream`
/// ran as when it connected.
pub fn peer(stream: &UnixStream) -> io::Result<libc::uid_t> {
    let (mut user, mut group) = (0, 0);
    // SAFETY: the descriptor is the stream's, open while it's borrowed;
    // getpeereid writes only the two numbers.
    if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut user, &mut group) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(user)
}
