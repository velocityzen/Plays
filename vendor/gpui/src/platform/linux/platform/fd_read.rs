//! Plays: reads of a pipe from another program, of the clipboard or of
//! files dropped, that give up once nothing has come for a while, where
//! one that never sent, nor closed its end, hung the app (see PLAYS.md).

use std::{io::Read as _, os::fd::AsRawFd, time::Duration};

use crate::Result;

/// How long a read from another program, of the clipboard or of
/// files dropped, waits for more. One that never sends, nor closes its end,
/// hung the app.
pub(crate) const READ_FD_WAIT: Duration = Duration::from_secs(2);

/// What a read of a pipe from another program got.
pub(crate) enum FdRead {
    /// All that was sent: the other end closed the pipe.
    Done(Vec<u8>),
    /// What came before nothing more did for the wait, and the pipe, made
    /// non-blocking, to read the rest from.
    Waiting(filedescriptor::FileDescriptor, Vec<u8>),
}

impl FdRead {
    /// All that was sent, or a `TimedOut` error if the read gave up.
    pub(crate) fn sent(self) -> Result<Vec<u8>> {
        match self {
            FdRead::Done(read) => Ok(read),
            FdRead::Waiting(..) => Err(std::io::Error::from(std::io::ErrorKind::TimedOut).into()),
        }
    }
}

/// What's sent down `fd`, waiting `wait` at most for each part.
pub(crate) fn read_fd_waiting(
    mut fd: filedescriptor::FileDescriptor,
    wait: Duration,
) -> Result<FdRead> {
    fd.set_non_blocking(true)?;
    let mut buffer = Vec::new();
    while !read_ready(&mut fd, &mut buffer)? {
        let mut ready = [filedescriptor::pollfd {
            fd: fd.as_raw_fd(),
            events: filedescriptor::POLLIN,
            revents: 0,
        }];
        match filedescriptor::poll(&mut ready, Some(wait)) {
            Ok(0) => return Ok(FdRead::Waiting(fd, buffer)),
            Ok(_) => {}
            Err(filedescriptor::Error::Poll(err))
                if err.kind() == std::io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err.into()),
        }
    }
    Ok(FdRead::Done(buffer))
}

/// Adds what non-blocking `fd` has now to `buffer`, and says
/// whether the other end has closed it.
pub(crate) fn read_ready(
    fd: &mut filedescriptor::FileDescriptor,
    buffer: &mut Vec<u8>,
) -> std::io::Result<bool> {
    use std::io::ErrorKind;

    let mut part = [0; 8192];
    loop {
        match fd.read(&mut part) {
            Ok(0) => return Ok(true),
            Ok(read) => buffer.extend_from_slice(&part[..read]),
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            Err(err) if err.kind() == ErrorKind::WouldBlock => return Ok(false),
            Err(err) => return Err(err),
        }
    }
}

#[cfg(test)]
#[path = "tests/fd_read.rs"]
mod tests;
