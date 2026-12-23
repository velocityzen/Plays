//! Listening for connections: how every server here takes them, so a fix
//! in one reaches them all. Each is served on a thread of its own
//! (`Listening`), but no more at once than a server takes, nor more from
//! one address than its share (`Connections`); or a server takes them one
//! after another itself (`Listener`).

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

/// A listener whose thread sleeps till there's a connection to take, or
/// it's told to stop: no timer wakes it. Woken by a `Waker`, not a
/// connection of its own, as this computer may not reach the address it
/// listens at, where it isn't let on the local network or has left it.
pub struct Listener {
    listener: mio::net::TcpListener,
    poll: Poll,
    events: Events,
    stopper: Arc<Stopper>,
}

/// What tells a `Listener` to stop, waking it.
pub struct Stopper {
    stop: Stop,
    waker: Waker,
}

impl Stopper {
    /// Take no more connections: whether it was woken to see it. If not,
    /// it stops as the next comes.
    pub fn stop(&self) -> bool {
        self.stop.stop();
        self.waker
            .wake()
            .inspect_err(|err| log::warn!("can't wake a listener to stop: {err}"))
            .is_ok()
    }

    /// Back once it's told to stop, however long that takes.
    #[cfg(any(test, feature = "testing"))]
    pub fn wait_till_stopped(&self) {
        while !self.stop.wait(Duration::from_secs(3600)) {}
    }
}

impl Listener {
    /// Listening with `listener`, and what stops it.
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

    /// The next connection, and where it's from, once there is one; none
    /// once it's told to stop. It's `Accepted`, so it closes for the other
    /// end however it's let go of.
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

/// How many connections a server has open at once.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub all: usize,
    /// How many of them from one address, so that one device, gone wrong
    /// or meaning harm, doesn't keep out the others.
    pub from_one: usize,
}

/// The connections open, each with whose it is and `of`, what its server
/// knows of it. More than its `limits` are closed as they come.
pub struct Connections<T = ()> {
    limits: Limits,
    /// Each by its number. Watched, so a test waits for as many as it
    /// looks for.
    open: Watched<HashMap<u64, Open<T>>>,
    next: AtomicU64,
}

/// A connection open.
pub struct Open<T = ()> {
    pub from: IpAddr,
    pub of: T,
    stream: TcpStream,
}

impl<T> Open<T> {
    /// Close it, whatever it's doing: its thread ends as it next reads or
    /// writes.
    pub fn close(&self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

impl<T: Default> Connections<T> {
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
    /// Those open, by number.
    pub fn open(&self) -> Changing<'_, HashMap<u64, Open<T>>> {
        self.open.lock()
    }

    /// Close those from the addresses `keep` doesn't keep.
    pub fn close_unless(&self, keep: impl Fn(IpAddr) -> bool) {
        for open in self.open().values() {
            if !keep(open.from) {
                open.close();
            }
        }
    }

    /// Once `count` are open, however long that takes.
    #[cfg(any(test, feature = "testing"))]
    pub fn wait_for(&self, count: usize) {
        self.open.wait_until(|open| open.len() == count);
    }
}

/// An open connection's place among them, given back once dropped.
pub struct Place<T = ()> {
    connections: Arc<Connections<T>>,
    number: u64,
}

impl<T> Drop for Place<T> {
    fn drop(&mut self) {
        self.connections.open().remove(&self.number);
    }
}

/// A connection taken, to be served.
pub struct Taken<T = ()> {
    // Dropped before the stream: whoever sees it closed can open another.
    place: Place<T>,
    pub stream: Accepted,
    pub from: IpAddr,
    /// When it was taken, by the server's clock.
    pub at: Instant,
}

impl<T> Taken<T> {
    /// Its number among the server's `Connections`.
    pub fn number(&self) -> u64 {
        self.place.number
    }
}

/// Listening at an address, each connection served on a thread of its own,
/// till it's dropped: then no more are taken, and those open close.
pub struct Listening<T = ()> {
    address: SocketAddr,
    stopper: Arc<Stopper>,
    thread: Option<JoinHandle<()>>,
    connections: Arc<Connections<T>>,
}

impl<T: Default + Send + 'static> Listening<T> {
    /// At `address`, on threads named for `name`, the connections timed by
    /// `clock` and kept in `connections`. Those `admit` doesn't let in are
    /// closed as they come, before they take a place or a thread.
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
    /// Where, at the port the system picked where it was given none.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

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
