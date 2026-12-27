//! Finds Roon Servers on the network.
//!
//! The browser regularly sends a SOOD query on every network interface, and
//! servers answer it. A server that does not answer for some time counts as
//! gone.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use network::clock::{self, Clock};
use network::events::{Events, Receiver};
use network::lock;
use network::room::{self, Room, room};
use network::sync::Stop;
use socket2::SockRef;

use crate::error::Result;
use crate::sood::{GROUP, Message, Server};

/// When to ask again: soon after the first, as datagrams get lost, then
/// now and then.
pub(crate) const ASK_AGAIN: Duration = Duration::from_secs(1);
pub(crate) const ASK_EVERY: Duration = Duration::from_secs(30);
/// How long after it last answered a server is gone: three times asked.
pub(crate) const GONE_AFTER: Duration = Duration::from_secs(100);
/// How long the thread hearing answers waits for one at most, should the
/// datagram that wakes it to stop be lost.
const LOOK_UP: Duration = Duration::from_secs(5);
/// How long it lets be a socket that can't be read.
const REST: Duration = Duration::from_secs(1);

/// A change in the list of servers.
pub type Found = network::Found<Server>;

/// A server that answered.
struct Entry {
    server: Server,
    last: Instant,
}

impl room::Heard for Entry {
    type Last = Instant;

    fn last(&self) -> Instant {
        self.last
    }

    fn is_at(&self, ip: IpAddr) -> bool {
        self.server.address.ip() == ip
    }
}

/// The servers that answered, by id: as many as `room` says at most.
#[derive(Default)]
struct Directory(HashMap<String, Entry>);

impl Directory {
    /// `server` answered at `now`: what that changes. One answering at two
    /// addresses, on two networks, is kept at the first while it answers
    /// there; so is one another claims to be.
    fn heard(&mut self, server: Server, now: Instant) -> Vec<Found> {
        if let Some(entry) = self.0.get_mut(&server.id) {
            if entry.server.address.ip() != server.address.ip() {
                return Vec::new();
            }
            entry.last = now;
            if entry.server == server {
                return Vec::new();
            }
            entry.server = server.clone();
            return vec![Found::Changed(server)];
        }
        let ip = server.address.ip();
        // But on loopback, which can't be heard from off this computer.
        let counted = Some(ip).filter(|ip| !ip.is_loopback());
        let mut found = Vec::new();
        match room(&self.0, counted.as_slice()) {
            Room::Free => {}
            Room::Of(oldest) => {
                let gone = self.0.remove(&oldest);
                found.extend(gone.map(|entry| Found::Removed(entry.server)));
            }
            Room::None(ip) => {
                log::debug!("roon: too many servers at {ip}; not {}", server.id);
                return found;
            }
        }
        found.push(Found::Added(server.clone()));
        let entry = Entry { server, last: now };
        self.0.insert(entry.server.id.clone(), entry);
        found
    }

    /// Those that haven't answered lately, gone at `now`.
    fn expire(&mut self, now: Instant) -> Vec<Found> {
        let gone = |entry: &Entry| entry.last + GONE_AFTER <= now;
        let expired = self.0.extract_if(|_, entry| gone(entry));
        expired
            .map(|(_, entry)| Found::Removed(entry.server))
            .collect()
    }

    fn servers(&self) -> Vec<Server> {
        let mut servers: Vec<Server> = self.0.values().map(|entry| entry.server.clone()).collect();
        servers.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        servers
    }
}

/// Where queries go.
#[derive(Clone, Copy)]
enum Network {
    /// SOOD's group and each network's broadcast address, on every
    /// interface.
    Everywhere,
    /// One address, as a fake server's.
    #[cfg(any(test, feature = "fake"))]
    At(SocketAddr),
}

/// What the browsing thread takes.
enum Input {
    Heard(Server),
    Stop,
}

/// What the browsing thread has.
struct Browsing {
    network: Network,
    socket: UdpSocket,
    directory: Arc<Mutex<Directory>>,
    found: Events<Found>,
    clock: Clock,
}

impl Browsing {
    fn ask(&self) {
        let query = Message::query(&format!("{:032x}", rand::random::<u128>())).bytes();
        let send = |to: SocketAddr| {
            if let Err(err) = self.socket.send_to(&query, to) {
                log::debug!("roon: asking {to}: {err}");
            }
        };
        match self.network {
            Network::Everywhere => {
                for interface in if_addrs::get_if_addrs().unwrap_or_default() {
                    let if_addrs::IfAddr::V4(address) = &interface.addr else {
                        continue;
                    };
                    if interface.is_loopback() || !interface.is_oper_up() {
                        continue;
                    }
                    match SockRef::from(&self.socket).set_multicast_if_v4(&address.ip) {
                        Ok(()) => send(GROUP.into()),
                        Err(err) => log::debug!("roon: asking on {}: {err}", address.ip),
                    }
                    if let Some(broadcast) = address.broadcast {
                        send(SocketAddrV4::new(broadcast, GROUP.port()).into());
                    }
                }
            }
            #[cfg(any(test, feature = "fake"))]
            Network::At(address) => send(address),
        }
    }

    fn tell(&self, found: Vec<Found>) {
        for found in found {
            log::debug!("roon: {found:?}");
            self.found.send(found);
        }
    }

    /// Take what's heard as it comes, asking again and letting go of what's
    /// gone as it's time to; until told to stop.
    fn run(self, inputs: &clock::Receiver<Input>) {
        let mut now = self.clock.now();
        let mut ask_at = now + ASK_AGAIN;
        self.ask();
        loop {
            match inputs.recv_within_from(now, ask_at.saturating_duration_since(now)) {
                Ok(Input::Heard(server)) => {
                    let found = lock(&self.directory).heard(server, self.clock.now());
                    self.tell(found);
                }
                Ok(Input::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            now = self.clock.now();
            if now >= ask_at {
                ask_at = now + ASK_EVERY;
                // Looked at as they're asked again, so each has had its
                // time to answer.
                let gone = lock(&self.directory).expire(now);
                self.tell(gone);
                self.ask();
            }
        }
    }
}

/// Read answers off `socket` until `stop`.
fn hear(socket: &UdpSocket, stop: &Stop, inputs: &clock::Sender<Input>) {
    let mut buffer = [0; 8 * 1024];
    while !stop.stopped() {
        match socket.recv_from(&mut buffer) {
            Ok((read, from)) => {
                let answer = Message::parse(&buffer[..read]);
                let server = answer.and_then(|answer| Server::answering(&answer, from.ip()));
                if let Some(server) = server
                    && inputs.send(Input::Heard(server)).is_err()
                {
                    return;
                }
            }
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) => {}
            Err(err) => {
                log::debug!("roon: {err}");
                stop.wait(REST);
            }
        }
    }
}

/// Finds servers in the background.
///
/// The search stops when the browser is dropped.
pub struct Browser {
    directory: Arc<Mutex<Directory>>,
    inputs: clock::Sender<Input>,
    socket: UdpSocket,
    stop: Arc<Stop>,
    threads: Vec<JoinHandle<()>>,
}

impl Browser {
    /// Starts to search on every network interface.
    ///
    /// The receiver gets a message each time that a server appears, changes or
    /// goes away.
    ///
    /// # Errors
    ///
    /// Returns an error if no socket can be opened or if the search thread
    /// cannot start.
    pub fn start() -> Result<(Self, Receiver<Found>)> {
        Self::start_on(Network::Everywhere, Clock::system())
    }

    /// Starts to search for one test server, which answers at the address
    /// `at`.
    ///
    /// The browser measures time with `clock`, which the test controls.
    ///
    /// # Errors
    ///
    /// Returns an error if no socket can be opened or if the search thread
    /// cannot start.
    #[cfg(any(test, feature = "fake"))]
    pub fn start_at(at: SocketAddr, clock: Clock) -> Result<(Self, Receiver<Found>)> {
        Self::start_on(Network::At(at), clock)
    }

    fn start_on(network: Network, clock: Clock) -> Result<(Self, Receiver<Found>)> {
        let address = match network {
            Network::Everywhere => Ipv4Addr::UNSPECIFIED,
            #[cfg(any(test, feature = "fake"))]
            Network::At(_) => Ipv4Addr::LOCALHOST,
        };
        let socket = UdpSocket::bind((address, 0))?;
        socket.set_broadcast(true)?;
        socket.set_read_timeout(Some(LOOK_UP))?;
        let directory = Arc::new(Mutex::new(Directory::default()));
        let stop = Arc::new(Stop::default());
        let (inputs, received) = clock::channel(&clock);
        let (found, receiver) = network::events::events();
        let browsing = Browsing {
            network,
            socket: socket.try_clone()?,
            directory: Arc::clone(&directory),
            found,
            clock,
        };
        let mut browser = Self {
            directory,
            inputs,
            socket,
            stop,
            threads: Vec::new(),
        };
        let hears = browser.socket.try_clone()?;
        let (stop, inputs) = (Arc::clone(&browser.stop), browser.inputs.clone());
        browser.threads.push(
            thread::Builder::new()
                .name("roon listen".into())
                .spawn(move || hear(&hears, &stop, &inputs))?,
        );
        browser.threads.push(
            thread::Builder::new()
                .name("roon browse".into())
                .spawn(move || browsing.run(&received))?,
        );
        Ok((browser, receiver))
    }

    /// Returns the servers that are known now, sorted by name.
    pub fn servers(&self) -> Vec<Server> {
        lock(&self.directory).servers()
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.stop.stop();
        let _ = self.inputs.send(Input::Stop);
        // A datagram to itself wakes the thread that hears them.
        if let Ok(address) = self.socket.local_addr() {
            let _ = self
                .socket
                .send_to(&[], (Ipv4Addr::LOCALHOST, address.port()));
        }
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
#[path = "tests/browser.rs"]
mod tests;
