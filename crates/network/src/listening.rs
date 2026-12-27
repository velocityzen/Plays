//! Accepts connections.
//!
//! There are two ways to run a server:
//!
//! - [`Listening`] serves each connection on its own thread. [`Connections`]
//!   limits how many are open at once, in total and for each address.
//! - [`Listener`] gives you one connection after another, and you serve them
//!   yourself.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use mio::{Events, Interest, Poll, Token, Waker};

use crate::Accepted;
use crate::clock::Clock;
use crate::sync::{Changing, Stop, Watched};

/// How long to wait after taking a connection failed, as it does while
/// the app is out of file descriptors, before trying again.
const TAKE_AGAIN: Duration = Duration::from_millis(100);
/// What wakes a listener's thread: a connection to take, or its waker.
const CONNECTION: Token = Token(0);
const WOKEN: Token = Token(1);

/// Waits for connections until it is told to stop.
///
/// The wait uses no timer. The [`Stopper`] wakes the thread directly, without
/// a connection to the listener. Such a connection can fail, for example when
/// the computer left the network.
pub struct Listener {
    listener: mio::net::TcpListener,
    poll: Poll,
    events: Events,
    stopper: Arc<Stopper>,
}

/// Stops a [`Listener`] from another thread.
pub struct Stopper {
    stop: Stop,
    waker: Waker,
}

impl Stopper {
    /// Tells the listener to accept no more connections.
    ///
    /// Returns `false` if the listener cannot be woken. It then stops when the
    /// next connection arrives.
    pub fn stop(&self) -> bool {
        self.stop.stop();
        self.waker
            .wake()
            .inspect_err(|err| log::warn!("can't wake a listener to stop: {err}"))
            .is_ok()
    }

    /// Waits until [`stop`](Self::stop) is called. There is no time limit.
    #[cfg(any(test, feature = "testing"))]
    pub fn wait_till_stopped(&self) {
        while !self.stop.wait(Duration::from_secs(3600)) {}
    }
}

impl Listener {
    /// Creates a listener from a bound socket, and the value that stops it.
    ///
    /// # Errors
    ///
    /// Returns an error if the operating system cannot watch the socket.
    pub fn new(listener: TcpListener) -> io::Result<(Self, Arc<Stopper>)> {
        listener.set_nonblocking(true)?;
        let mut listener = mio::net::TcpListener::from_std(listener);
        let poll = Poll::new()?;
        (poll.registry()).register(&mut listener, CONNECTION, Interest::READABLE)?;
        let stopper = Arc::new(Stopper {
            stop: Stop::default(),
            waker: Waker::new(poll.registry(), WOKEN)?,
        });
        let listener = Self {
            listener,
            poll,
            events: Events::with_capacity(2),
            stopper: Arc::clone(&stopper),
        };
        Ok((listener, stopper))
    }

    /// Waits for the next connection, and returns it with the address that it
    /// comes from.
    ///
    /// Returns `None` after the listener is told to stop.
    pub fn take(&mut self) -> Option<(Accepted, IpAddr)> {
        let Self {
            listener,
            poll,
            events,
            stopper,
        } = self;
        let accept = || listener.accept().map(|(stream, at)| (stream.into(), at));
        let sleep = |most| match poll.poll(events, most) {
            Err(err) if err.kind() != io::ErrorKind::Interrupted => {
                log::warn!("can't wait for a connection: {err}");
                stopper.stop.wait(TAKE_AGAIN);
            }
            _ => {}
        };
        take(accept, sleep, &stopper.stop)
    }
}

/// The next connection `accept` gives, none once `stop` says so, asleep
/// with `sleep` till there may be one: for so long at most, if it's given
/// how long.
fn take(
    mut accept: impl FnMut() -> io::Result<(TcpStream, SocketAddr)>,
    mut sleep: impl FnMut(Option<Duration>),
    stop: &Stop,
) -> Option<(Accepted, IpAddr)> {
    while !stop.stopped() {
        let taken = accept().and_then(|(stream, at)| {
            let stream = Accepted::from(stream);
            // Taken as the listener is, on macOS.
            stream.set_nonblocking(false)?;
            // As an address of its own version, where IPv4's comes to
            // IPv6's listener.
            Ok((stream, at.ip().to_canonical()))
        });
        match taken {
            Ok(taken) => return Some(taken),
            // Taken them all: till there's another, or it's woken.
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => sleep(None),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            // Still there to take, or another may come: trying again
            // after a while, unless it's woken.
            Err(err) => {
                log::debug!("can't take a connection: {err}");
                sleep(Some(TAKE_AGAIN));
            }
        }
    }
    None
}

/// The number of connections that a server keeps open at once.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The limit for all connections together.
    pub all: usize,
    /// The limit for each address, so that one device cannot take all
    /// connections.
    pub from_one: usize,
}

/// The open connections of a server.
///
/// A connection over the limit is closed when it arrives. The type `T` is
/// extra data that the server stores for each connection.
pub struct Connections<T = ()> {
    limits: Limits,
    /// Each by its number. Watched, so a test waits for as many as it
    /// looks for.
    open: Watched<HashMap<u64, Open<T>>>,
    next: AtomicU64,
}

/// An open connection.
pub struct Open<T = ()> {
    /// The address that the connection comes from.
    pub from: IpAddr,
    /// The extra data of the server.
    pub of: T,
    stream: TcpStream,
}

impl<T> Open<T> {
    /// Closes the connection. The next read or write on its thread fails,
    /// which ends the thread.
    pub fn close(&self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

impl<T: Default> Connections<T> {
    /// Creates an empty list of connections with these limits.
    pub fn new(limits: Limits) -> Arc<Self> {
        Arc::new(Self {
            limits,
            open: Watched::new(HashMap::new()),
            next: AtomicU64::new(1),
        })
    }

    /// A place for `stream`, from `from`, unless too many are open.
    fn place(self: &Arc<Self>, stream: &TcpStream, from: IpAddr) -> Option<Place<T>> {
        let kept = stream
            .try_clone()
            .inspect_err(|err| log::debug!("can't take a connection from {from}: {err}"))
            .ok()?;
        let mut open = self.open.lock();
        let theirs = open.values().filter(|open| open.from == from).count();
        if open.len() >= self.limits.all || theirs >= self.limits.from_one {
            log::debug!(
                "{} connections open, {theirs} from {from}: closing another",
                open.len()
            );
            return None;
        }
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        let kept = Open {
            from,
            of: T::default(),
            stream: kept,
        };
        open.insert(number, kept);
        Some(Place {
            connections: Arc::clone(self),
            number,
        })
    }
}

impl<T> Connections<T> {
    /// Locks and returns the open connections, by number.
    pub fn open(&self) -> Changing<'_, HashMap<u64, Open<T>>> {
        self.open.lock()
    }

    /// Closes each connection for which `keep` returns `false`. The argument
    /// of `keep` is the address of the connection.
    pub fn close_unless(&self, keep: impl Fn(IpAddr) -> bool) {
        for open in self.open().values() {
            if !keep(open.from) {
                open.close();
            }
        }
    }

    /// Waits until exactly `count` connections are open. There is no time
    /// limit.
    #[cfg(any(test, feature = "testing"))]
    pub fn wait_for(&self, count: usize) {
        self.open.wait_until(|open| open.len() == count);
    }
}

/// A place in the list of open connections. It becomes free when this value is
/// dropped.
pub struct Place<T = ()> {
    connections: Arc<Connections<T>>,
    number: u64,
}

impl<T> Drop for Place<T> {
    fn drop(&mut self) {
        self.connections.open().remove(&self.number);
    }
}

/// A connection that was accepted and is ready to be served.
pub struct Taken<T = ()> {
    // Dropped before the stream: whoever sees it closed can open another.
    place: Place<T>,
    /// The connection.
    pub stream: Accepted,
    /// The address that the connection comes from.
    pub from: IpAddr,
    /// The time when the connection was accepted, on the clock of the server.
    pub at: Instant,
}

impl<T> Taken<T> {
    /// Returns the number of this connection in [`Connections::open`].
    pub fn number(&self) -> u64 {
        self.place.number
    }
}

/// A running server, which serves each connection on its own thread.
///
/// When this value is dropped, the server accepts no more connections and
/// closes the open ones.
pub struct Listening<T = ()> {
    address: SocketAddr,
    stopper: Arc<Stopper>,
    thread: Option<JoinHandle<()>>,
    connections: Arc<Connections<T>>,
}

impl<T: Default + Send + 'static> Listening<T> {
    /// Starts a server at `address`.
    ///
    /// The server calls `admit` with the address of each new connection, and
    /// closes the connection if the result is `false`. It calls `serve` for
    /// all other connections, on a new thread. The `name` is part of the
    /// thread names. The server stores its open connections in `connections`,
    /// and reads the time of arrival from `clock`.
    ///
    /// # Errors
    ///
    /// Returns an error if the address cannot be used, or if the thread that
    /// accepts connections cannot start.
    pub fn start(
        address: SocketAddr,
        name: &str,
        (connections, clock): (Arc<Connections<T>>, Clock),
        admit: impl Fn(IpAddr) -> bool + Send + 'static,
        serve: impl Fn(Taken<T>) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind(address)?;
        let address = listener.local_addr()?;
        let (mut listener, stopper) = Listener::new(listener)?;
        let serve = Arc::new(serve);
        let each = format!("{name} connection");
        let kept = Arc::clone(&connections);
        let taking = move || {
            while let Some((stream, from)) = listener.take() {
                if !admit(from) {
                    log::debug!("{each}: {from} isn't let in; closing");
                    continue;
                }
                let at = clock.now();
                let Some(place) = kept.place(&stream, from) else {
                    continue;
                };
                let taken = Taken {
                    place,
                    stream,
                    from,
                    at,
                };
                let serve = Arc::clone(&serve);
                let spawned = thread::Builder::new()
                    .name(each.clone())
                    .spawn(move || serve(taken));
                if let Err(err) = spawned {
                    log::warn!("{each}: can't take one from {from}: {err}");
                }
            }
        };
        let thread = thread::Builder::new().name(name.into()).spawn(taking)?;
        Ok(Self {
            address,
            stopper,
            thread: Some(thread),
            connections,
        })
    }
}

impl<T> Listening<T> {
    /// Returns the address of the server. If you started it with port 0, this
    /// has the port that the system chose.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Returns the open connections.
    pub fn connections(&self) -> &Arc<Connections<T>> {
        &self.connections
    }
}

impl<T> Drop for Listening<T> {
    fn drop(&mut self) {
        // Seen at once, waking it where it waits for a connection.
        let woken = self.stopper.stop();
        if let Some(thread) = self.thread.take()
            && woken
        {
            let _ = thread.join();
        }
        // None is taken now: those open, answering or waiting, close.
        self.connections.close_unless(|_| false);
    }
}

#[cfg(test)]
#[path = "tests/listening.rs"]
mod tests;
