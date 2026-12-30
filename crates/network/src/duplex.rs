//! A connection that one thread reads, writes and times.
//!
//! A [`Duplex`] never waits in a read or in a write. Its thread waits in one
//! place, [`Duplex::wait`], which returns when the other side sent something,
//! when it takes more, when a [`Bell`] rings, or at a given time. One thread
//! can then have the connection, its state and its timers to itself, so they
//! need no lock.

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::Arc;
use std::time::Instant;

use mio::{Events, Interest, Poll, Token, Waker};

use crate::clock::Clock;

/// What ends a wait: the connection, or its bell.
const CONNECTION: Token = Token(0);
const RUNG: Token = Token(1);

/// A TCP connection for one thread, which closes completely when it is
/// dropped.
///
/// A read or a write that would wait returns an error of the kind
/// [`WouldBlock`](io::ErrorKind::WouldBlock) instead. Read and write until you
/// get that error, and only then call [`wait`](Self::wait). A wait reports each
/// change once, so data that you did not read does not end the next wait.
pub struct Duplex {
    stream: mio::net::TcpStream,
    poll: Poll,
    events: Events,
    bell: Bell,
    clock: Clock,
}

/// Ends the wait of a [`Duplex`] from another thread. You can clone it.
#[derive(Clone)]
pub struct Bell(Arc<Waker>);

impl Bell {
    /// Ends the wait of the connection, or its next wait if it does not wait
    /// now.
    pub fn ring(&self) {
        if let Err(err) = self.0.wake() {
            log::warn!("can't wake a connection's thread: {err}");
        }
    }
}

impl Duplex {
    /// Wraps `stream`. Waits use the time of `clock`.
    ///
    /// # Errors
    ///
    /// Returns an error if the operating system cannot watch the socket.
    pub fn new(stream: TcpStream, clock: &Clock) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        let mut stream = mio::net::TcpStream::from_std(stream);
        let poll = Poll::new()?;
        let interest = Interest::READABLE | Interest::WRITABLE;
        poll.registry()
            .register(&mut stream, CONNECTION, interest)?;
        let waker = Arc::new(Waker::new(poll.registry(), RUNG)?);
        #[cfg(any(test, feature = "testing"))]
        clock.wakes(&waker);
        Ok(Self {
            stream,
            poll,
            events: Events::with_capacity(2),
            bell: Bell(waker),
            clock: clock.clone(),
        })
    }

    /// Returns the bell that ends the waits of this connection.
    pub fn bell(&self) -> Bell {
        self.bell.clone()
    }

    /// Returns the clock that the waits use.
    pub fn clock(&self) -> &Clock {
        &self.clock
    }

    /// Waits until the connection can be read or written again, until its bell
    /// rings, or until the clock shows `until`. It can also return earlier for
    /// no reason, so look at everything again.
    ///
    /// # Errors
    ///
    /// Returns an error if the operating system cannot wait for the socket.
    pub fn wait(&mut self, until: Option<Instant>) -> io::Result<()> {
        let Self { poll, events, .. } = self;
        self.clock
            .sleep(until, |most| match poll.poll(events, most) {
                Err(err) if err.kind() == io::ErrorKind::Interrupted => Ok(()),
                waited => waited,
            })
    }

    /// Closes the connection in both directions.
    ///
    /// # Errors
    ///
    /// Returns an error if the connection is closed already.
    pub fn shutdown(&self) -> io::Result<()> {
        self.stream.shutdown(Shutdown::Both)
    }
}

impl Read for Duplex {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stream.read(buf)
    }
}

impl Write for Duplex {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

impl Drop for Duplex {
    /// Shut, as a process started at the wrong moment may have it too
    /// (`Accepted`).
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

#[cfg(test)]
#[path = "tests/duplex.rs"]
mod tests;
