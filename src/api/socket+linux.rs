//! The parts of the socket that are specific to Linux.

use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

/// Returns the folder in `$XDG_RUNTIME_DIR`, or `None` if it is not set. The
/// socket goes in a folder there.
pub fn runtime_dir() -> Option<PathBuf> {
    dirs::runtime_dir()
}

/// Returns the id of the user that the process at the other end of `stream`
/// ran as when it connected.
pub fn peer(stream: &UnixStream) -> io::Result<libc::uid_t> {
    let mut found = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut length = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: the descriptor is the stream's, open while it's borrowed;
    // getsockopt writes at most `length` bytes, a ucred's, into `found`.
    let got = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut found).cast(),
            &mut length,
        )
    };
    if got != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(found.uid)
}
