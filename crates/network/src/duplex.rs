//! A connection that one thread reads, writes and times.
//!
//! A [`Connection`] never waits in a read or in a write. Its thread waits in
//! one place, [`Poller::wait`], which returns when the other side sent
//! something, when it takes more, when another thread gives an order with
//! [`Orders`], or at a given time. One thread can then have the connection, its
//! state and its timers to itself, so they need no lock.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use mio::{Events, Interest, Poll, Token, Waker};

use crate::clock::Clock;

/// What ends a wait: a connection, or an order.
const CONNECTION: Token = Token(0);
const ORDER: Token = Token(1);

/// The one place where a thread waits for everything that it works on.
///
/// It can outlive its connection, and then watch another one.
pub struct Poller {
    poll: Poll,
    events: Events,
    waker: Arc<Waker>,
    clock: Clock,
}

impl Poller {
    /// Creates a poller with no connection. Waits use the time of `clock`.
    ///
    /// # Errors
    ///
    /// Returns an error if the operating system cannot provide one.
    pub fn new(clock: &Clock) -> io::Result<Self> {
        let poll = Poll::new()?;
        let waker = Arc::new(Waker::new(poll.registry(), ORDER)?);
        #[cfg(any(test, feature = "testing"))]
        clock.wakes(&waker);
        Ok(Self {
            poll,
            events: Events::with_capacity(2),
            waker,
            clock: clock.clone(),
        })
    }

    /// Wraps `stream`, and ends waits when it can be read or written again.
    ///
    /// # Errors
    ///
    /// Returns an error if the operating system cannot watch the socket.
    pub fn watch(&self, stream: TcpStream) -> io::Result<Connection> {
        stream.set_nonblocking(true)?;
        let mut stream = mio::net::TcpStream::from_std(stream);
        let interest = Interest::READABLE | Interest::WRITABLE;
        (self.poll.registry()).register(&mut stream, CONNECTION, interest)?;
        Ok(Connection(stream))
    }

    /// Returns the way for other threads to give orders to the thread that
    /// waits here, and the receiver of these orders.
    pub fn orders<T>(&self) -> (Orders<T>, mpsc::Receiver<T>) {
        let (given, taken) = mpsc::channel();
        let waker = Arc::clone(&self.waker);
        (Orders { given, waker }, taken)
    }

    /// Returns the clock that the waits use.
    pub fn clock(&self) -> &Clock {
        &self.clock
    }

    /// Waits until the connection can be read or written again, until another
    /// thread gives an order, or until the clock shows `until`. It can also
    /// return earlier for no reason, so look at everything again.
    ///
    /// An order that comes before the wait ends it at once.
    ///
    /// # Errors
    ///
    /// Returns an error if the operating system cannot wait.
    pub fn wait(&mut self, until: Option<Instant>) -> io::Result<()> {
        let Self { poll, events, .. } = self;
        self.clock
            .sleep(until, |most| match poll.poll(events, most) {
                Err(err) if err.kind() == io::ErrorKind::Interrupted => Ok(()),
                waited => waited,
            })
    }
}

/// Gives orders to the thread that waits in a [`Poller`]. You can clone it.
pub struct Orders<T> {
    given: mpsc::Sender<T>,
    waker: Arc<Waker>,
}

impl<T> Orders<T> {
    /// Gives `order`, and ends the wait of the thread.
    ///
    /// # Errors
    ///
    /// Returns an error of the kind [`NotConnected`](io::ErrorKind::NotConnected)
    /// if the thread takes no more orders.
    pub fn give(&self, order: T) -> io::Result<()> {
        (self.given.send(order)).map_err(|_| io::Error::from(io::ErrorKind::NotConnected))?;
        self.nudge();
        Ok(())
    }

    /// Ends the wait of the thread without an order, so that it looks at
    /// everything again. If it does not wait now, this ends its next wait.
    pub fn nudge(&self) {
        if let Err(err) = self.waker.wake() {
            log::warn!("can't wake a connection's thread: {err}");
        }
    }
}

impl<T> Clone for Orders<T> {
    fn clone(&self) -> Self {
        Self {
            given: self.given.clone(),
            waker: Arc::clone(&self.waker),
        }
    }
}

/// A TCP connection for one thread, which closes completely when it is
/// dropped.
///
/// A read or a write that would wait returns an error of the kind
/// [`WouldBlock`](io::ErrorKind::WouldBlock) instead. Read and write until you
/// get that error, and only then call [`Poller::wait`]. A wait reports each
/// change once, so data that you did not read does not end the next wait.
pub struct Connection(mio::net::TcpStream);

impl Connection {
    /// Closes the connection in both directions.
    ///
    /// # Errors
    ///
    /// Returns an error if the connection is closed already.
    pub fn shutdown(&self) -> io::Result<()> {
        self.0.shutdown(Shutdown::Both)
    }
}

impl Read for Connection {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for Connection {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Drop for Connection {
    /// Shut, as a process started at the wrong moment may have it too
    /// (`Accepted`).
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

/// Messages that wait until the other side of a [`Connection`] takes them.
pub struct Outbox {
    messages: VecDeque<Vec<u8>>,
    /// How much of the first message the other side has.
    sent: usize,
    /// When the first message was first tried, if it was.
    since: Option<Instant>,
    within: Duration,
}

impl Outbox {
    /// Creates an empty outbox. The other side has the time `within` to take
    /// each message.
    pub fn new(within: Duration) -> Self {
        Self {
            messages: VecDeque::new(),
            sent: 0,
            since: None,
            within,
        }
    }

    /// Adds `message` after those that wait. An empty message is ignored.
    pub fn push(&mut self, message: Vec<u8>) {
        if !message.is_empty() {
            self.messages.push_back(message);
        }
    }

    /// Returns the number of messages that wait.
    pub fn len(&self) -> usize {
        self.messages.len()
    }

    /// Returns `true` if no message waits.
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    /// Returns the time when [`flush`](Self::flush) must be called again even
    /// if the other side takes nothing, because its time is over then.
    pub fn deadline(&self) -> Option<Instant> {
        self.since.map(|since| since + self.within)
    }

    /// Sends the messages for as long as `connection` takes them.
    ///
    /// `now` is the current time. Messages can still wait after this. Call it
    /// again after a wait.
    ///
    /// # Errors
    ///
    /// Returns an error of the kind [`TimedOut`](io::ErrorKind::TimedOut) if
    /// the other side did not take a whole message in time. Returns another
    /// error if the connection is lost.
    pub fn flush(&mut self, connection: &mut impl Write, now: Instant) -> io::Result<()> {
        while let Some(message) = self.messages.front() {
            let since = *self.since.get_or_insert(now);
            match connection.write(&message[self.sent..]) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => {
                    self.sent += n;
                    if self.sent == message.len() {
                        self.messages.pop_front();
                        self.sent = 0;
                        self.since = None;
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                    if now < since + self.within {
                        return Ok(());
                    }
                    log::info!("the other side took nothing for {:?}", self.within);
                    return Err(io::ErrorKind::TimedOut.into());
                }
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "tests/duplex.rs"]
mod tests;
