//! Where the stream server listens: at each of this computer's addresses
//! a cast's device reaches it at, on a port of its own there, while a cast
//! there has a URL of the server's. Not at every address it has, so hosts
//! on another network, over a VPN or another network card, can't reach it
//! for devices it isn't the way to.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, OnceLock};

use network::clock::Clock;
use network::listening::{Connections, Listening};

use crate::Error;
use crate::certificate::Certificate;
use crate::http::{self, Handler};

/// The addresses casts' devices reach the server at, each with what they're
/// told of it, and listening there while one of them is served.
#[derive(Default)]
pub(crate) struct Places(HashMap<SocketAddr, Place>);

#[derive(Default)]
struct Place {
    told: Arc<Told>,
    listening: Option<Listening>,
}

/// What casts' devices are told of an address the server is reached at,
/// the same while there's a cast there.
#[derive(Debug, Default)]
pub(crate) struct Told {
    /// The port last listened on, 0 till it is.
    port: AtomicU16,
    /// What it proves itself with to another Plays, once one is cast to
    /// there.
    certificate: OnceLock<Certificate>,
}

impl Told {
    /// The port there, which casts have their URLs at.
    pub(crate) fn port(&self) -> u16 {
        self.port.load(Ordering::Relaxed)
    }

    /// The certificate there, if it has one.
    pub(crate) fn certificate(&self) -> Option<&Certificate> {
        self.certificate.get()
    }

    /// A certificate there, for `address`, made unless it has one.
    pub(crate) fn certify(&self, address: IpAddr) -> Result<(), Error> {
        if self.certificate.get().is_none() {
            let made = Certificate::new(address)?;
            // Made elsewhere meanwhile, that one is as good.
            let _ = self.certificate.set(made);
        }
        Ok(())
    }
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
    /// What a cast at `at` tells its device of it.
    pub(crate) fn told(&mut self, at: SocketAddr) -> Arc<Told> {
        Arc::clone(&self.0.entry(at).or_default().told)
    }

    /// Listen at `at`, unless it's listened at, as `start` does, for casts
    /// there, which tell their devices of it what `told` has.
    pub(crate) fn listen(
        &mut self,
        at: SocketAddr,
        told: &Arc<Told>,
        start: impl FnOnce(SocketAddr) -> Result<Listening, Error>,
    ) -> Result<(), Error> {
        let place = self.0.entry(at).or_insert_with(|| Place {
            told: Arc::clone(told),
            listening: None,
        });
        if place.listening.is_none() {
            let started = start(at)?;
            let port = started.address().port();
            place.told.port.store(port, Ordering::Relaxed);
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
                    .connections()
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
            .map(|listening| listening.connections().open().len())
            .sum()
    }

    /// Where it's listened, at the port the system picked, in order.
    pub(crate) fn listening(&self) -> Vec<SocketAddr> {
        let mut at: Vec<_> = self
            .0
            .values()
            .filter_map(|place| place.listening.as_ref())
            .map(Listening::address)
            .collect();
        at.sort();
        at
    }
}

/// Listen at `address`, answering as `handler` does the peers `admit` lets
/// in, over TLS with the certificate in `told` where they start it.
pub(crate) fn listen(
    address: SocketAddr,
    told: Arc<Told>,
    handler: Handler,
    admit: impl Fn(IpAddr) -> bool + Send + 'static,
) -> Result<Listening, Error> {
    let clock = Clock::system();
    let timed = (Connections::new(http::LIMITS), clock.clone());
    let listening = Listening::start(address, "stream-server", timed, admit, move |taken| {
        http::serve(&taken, &clock, &handler, told.certificate());
    })?;
    log::info!("stream server on {}", listening.address());
    Ok(listening)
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
