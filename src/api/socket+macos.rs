use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

/// None: the socket goes in the config folder.
pub fn runtime_dir() -> Option<PathBuf> {
    None
}

/// The user whose process is at the other end of `stream`, as it
/// connected.
pub fn peer(stream: &UnixStream) -> io::Result<libc::uid_t> {
    let (mut user, mut group) = (0, 0);
    // SAFETY: the descriptor is the stream's, open while it's borrowed;
    // getpeereid writes only the two numbers.
    if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut user, &mut group) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(user)
}
