//! Where the stream server listens: at each of this computer's addresses
//! a cast's device reaches it at, on a port of its own there, while a cast
//! there has a URL of the server's. Not at every address it has, so hosts
//! on another network, over a VPN or another network card, can't reach it
//! for devices it isn't the way to.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};
use std::thread::{self, JoinHandle};

use mio::Waker;
use network::clock::Clock;
use network::sync::Stop;

use crate::Error;
use crate::http::{self, Handler};

/// The addresses casts' devices reach the server at, each with its port
/// there, which their URLs have, and listening there while one of them is
/// served.
#[derive(Default)]
pub(crate) struct Places(HashMap<SocketAddr, Place>);

#[derive(Default)]
struct Place {
    /// The port last listened on, 0 till it is.
    port: Arc<AtomicU16>,
    listening: Option<Listening>,
}

/// A cast, as where it's listened for goes by.
pub(crate) struct Kept {
    /// Where it's listened for.
    pub(crate) at: SocketAddr,
    /// Whether its device gets anything from the server.
    pub(crate) served: bool,
    pub(crate) device: IpAddr,
}

impl Places {
    /// The port at `at`, which a cast there has its URLs at.
    pub(crate) fn port(&mut self, at: SocketAddr) -> Arc<AtomicU16> {
        Arc::clone(&self.0.entry(at).or_default().port)
    }

    /// Listen at `at`, unless it's listened at, as `start` does, for casts
    /// there, whose URLs have the port in `port`.
    pub(crate) fn listen(
        &mut self,
        at: SocketAddr,
        port: &Arc<AtomicU16>,
        start: impl FnOnce(SocketAddr) -> Result<Listening, Error>,
    ) -> Result<(), Error> {
        let place = self.0.entry(at).or_insert_with(|| Place {
            port: Arc::clone(port),
            listening: None,
        });
        if place.listening.is_none() {
            let started = start(at)?;
            place.port.store(started.address.port(), Ordering::Relaxed);
            place.listening = Some(started);
        }
        Ok(())
    }

    /// As `casts` are: no longer listening where none is served, and
    /// forgetting where none is; where one is, the connections from devices
    /// no cast there is for closed.
    pub(crate) fn settle(&mut self, casts: &[Kept]) {
        self.0.retain(|at, place| {
            let here = || casts.iter().filter(|cast| cast.at == *at);
            if here().next().is_none() {
                return false;
            }
            if !here().any(|cast| cast.served) {
                place.listening = None;
            } else if let Some(listening) = &place.listening {
                listening
                    .connections
                    .close_unless(|peer| here().any(|cast| cast.device == peer));
            }
            true
        });
    }

    /// How many connections from devices are open, wherever it listens.
    pub(crate) fn connections(&self) -> usize {
        self.0
            .values()
            .filter_map(|place| place.listening.as_ref())
            .map(|listening| listening.connections.len())
            .sum()
    }

    /// Where it's listened, at the port the system picked, in order.
    pub(crate) fn listening(&self) -> Vec<SocketAddr> {
        let mut at: Vec<_> = self
            .0
            .values()
            .filter_map(|place| place.listening.as_ref())
            .map(|listening| listening.address)
            .collect();
        at.sort();
        at
    }
}

/// Listening for casts' devices, and the connections taken from them.
pub(crate) struct Listening {
    /// Where, at the port the system picked.
    address: SocketAddr,
    stop: Arc<Stop>,
    /// Wakes its thread, which sleeps till a connection comes, to see it's
    /// told to stop.
    waker: Waker,
    thread: Option<JoinHandle<()>>,
    connections: Arc<http::Connections>,
}

impl Listening {
    /// At `address`, answering as `handler` does the peers `admit` lets in.
    pub(crate) fn start(
        address: SocketAddr,
        handler: Handler,
        admit: impl Fn(IpAddr) -> bool + Send + 'static,
    ) -> Result<Self, Error> {
        let listener = TcpListener::bind(address)?;
        let address = listener.local_addr()?;
        let (listener, waker) = http::Listener::new(listener)?;
        let stop = Arc::new(Stop::default());
        let connections = Arc::new(http::Connections::default());
        let thread = {
            let stop = Arc::clone(&stop);
            let connections = Arc::clone(&connections);
            thread::Builder::new()
                .name("stream-server".into())
                .spawn(move || {
                    http::serve(
                        listener,
                        handler,
                        admit,
                        connections,
                        &stop,
                        &Clock::system(),
                    );
                })?
        };
        log::info!("stream server on {address}");
        Ok(Self {
            address,
            stop,
            waker,
            thread: Some(thread),
            connections,
        })
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        // Seen at once, waking it where it waits for a connection.
        self.stop.stop();
        let woken = self.waker.wake();
        if let Err(err) = &woken {
            // Left to stop as the next connection wakes it.
            log::warn!(
                "stream server on {}: can't wake it to stop: {err}",
                self.address
            );
        }
        if let Some(thread) = self.thread.take()
            && woken.is_ok()
        {
            let _ = thread.join();
        }
        // None is taken now: those open, sending or waiting, close.
        self.connections.close_unless(|_| false);
        log::info!("stream server on {} stopped", self.address);
    }
}

/// The address a device at `device` reaches this computer at, served
/// from `served`: the one a packet to it goes out from, in its zone where
/// it's link-local, as it's listened at; its URLs have it without the
/// zone, which is this computer's own.
pub(crate) fn local_address(device: SocketAddr, served: SocketAddr) -> Result<SocketAddr, Error> {
    if device.is_ipv6() && served.is_ipv4() {
        return Err(Error::Unsupported(
            "the device has an IPv6 address, and media is served over IPv4".into(),
        ));
    }
    if device.ip().is_loopback() {
        return Ok(SocketAddr::new(device.ip(), 0));
    }
    let any = match device {
        SocketAddr::V4(_) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        SocketAddr::V6(_) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
    };
    let socket = UdpSocket::bind(SocketAddr::new(any, 0))?;
    // Connecting a UDP socket sends nothing; it only picks the route, which
    // for a link-local address is its zone's.
    let mut to = device;
    to.set_port(9);
    socket.connect(to)?;
    let mut local = socket.local_addr()?;
    local.set_port(0);
    Ok(local)
}

#[cfg(test)]
#[path = "tests/listening.rs"]
mod tests;
