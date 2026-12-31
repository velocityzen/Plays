//! Announces a receiver with SSDP.
//!
//! The receiver sends an announcement on each network of this computer, with
//! the address that it has there. It repeats the announcement before the old
//! one expires, and when a new network appears. It also answers searches, and
//! says goodbye at the end. All announcements use IPv4, because every renderer
//! supports it.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use network::sync::Stop;
use socket2::SockRef;

use crate::browser::{group_listener, interfaces};
use crate::http;
use crate::receiver::{Keeper, Owner, Serving, Site};
#[cfg(any(test, feature = "fake"))]
use crate::ssdp::MEDIA_RENDERER;
use crate::ssdp::{self, Advert, Message};

/// How often it looks for another network.
const LOOK: Duration = Duration::from_secs(1);
/// How soon it says it's here a second time, as datagrams get lost.
const AGAIN: Duration = Duration::from_secs(1);
/// How many times it says so before what it said lapses.
const TOLD_WHILE_IT_HOLDS: u32 = 3;
/// How often a thread hearing searches looks whether it's to stop.
const TICK: Duration = Duration::from_millis(250);

/// The networks told it's here, by this computer's address there: when
/// last, and whether twice.
#[derive(Default)]
struct Told(HashMap<Ipv4Addr, (Instant, bool)>);

impl Told {
    /// Those of the networks `here` to tell at `now`, as what it says
    /// holds for `max_age`: one new, one told once a while ago, and one
    /// where what it said lapses before long. They're told then; those not
    /// here anymore are forgotten.
    fn due(&mut self, here: &[Ipv4Addr], now: Instant, max_age: Duration) -> Vec<Ipv4Addr> {
        self.0.retain(|address, _| here.contains(address));
        let every = max_age / TOLD_WHILE_IT_HOLDS;
        here.iter()
            .copied()
            .filter(|address| {
                let told = self.0.get(address);
                let due = told
                    .is_none_or(|(last, twice)| now >= *last + if *twice { every } else { AGAIN });
                if due {
                    self.0.insert(*address, (now, told.is_some()));
                }
                due
            })
            .collect()
    }
}

impl Site {
    /// It as SSDP tells of it, as a `kind`, at `ip`, to hold for `max_age`.
    fn advert(&self, kind: &str, ip: IpAddr, max_age: Duration) -> Advert {
        Advert {
            udn: self.config.udn.clone(),
            kind: kind.to_owned(),
            location: self.location(ip),
            max_age,
        }
    }

    /// This computer's address that `to` reaches it at, in its zone, on no
    /// port: its own, or, listening at them all, the one facing `to`.
    fn facing(&self, to: SocketAddr) -> io::Result<SocketAddr> {
        if self.address.ip().is_unspecified() {
            return http::local_address_towards(to);
        }
        let mut own = self.address;
        own.set_port(0);
        Ok(own)
    }

    /// This computer's addresses that it takes senders at over IPv4.
    pub(crate) fn networks(&self) -> Vec<Ipv4Addr> {
        match self.address.ip() {
            own if own.is_unspecified() => interfaces().v4,
            IpAddr::V4(own) => vec![own],
            IpAddr::V6(_) => Vec::new(),
        }
    }

    /// Send each of `datagrams` to `group`, on the network where this
    /// computer is at `address`.
    fn multicast(&self, group: SocketAddrV4, address: Ipv4Addr, datagrams: &[String]) {
        let sent = UdpSocket::bind((address, 0)).and_then(|socket| {
            // As UPnP asks, to cross a router or so.
            socket.set_multicast_ttl_v4(2)?;
            SockRef::from(&socket).set_multicast_if_v4(&address)?;
            for datagram in datagrams {
                socket.send_to(datagram.as_bytes(), group)?;
            }
            Ok(())
        });
        if let Err(err) = sent {
            log::debug!("dlna receiver: telling {address}'s network: {err}");
        }
    }

    /// Say it's gone to `group`, on every network.
    fn say_byebye(&self, group: SocketAddrV4) {
        let byebyes: Vec<String> = ssdp::kinds(&self.config.udn)
            .into_iter()
            .map(|kind| ssdp::byebye(&self.config.udn, kind))
            .collect();
        for address in self.networks() {
            self.multicast(group, address, &byebyes);
        }
    }
}

impl<K: Keeper> Serving<K> {
    /// Answer a search for `target` from `from`: once for each thing it is
    /// that's searched for, from the address it's then found at.
    fn answer_search(&self, target: &str, from: SocketAddr) -> io::Result<()> {
        let kinds = ssdp::answering(target, &self.site.config.udn);
        if kinds.is_empty() {
            return Ok(());
        }
        let max_age = self.keeper.with(|core| {
            let owner = &mut core.owner;
            owner.answers_search().then(|| owner.max_age())
        });
        let Some(max_age) = max_age else {
            return Ok(());
        };
        let here = self.site.facing(from)?;
        let socket = UdpSocket::bind(here)?;
        for kind in kinds {
            let answer = ssdp::answer(&self.site.advert(kind, here.ip(), max_age));
            socket.send_to(answer.as_bytes(), from)?;
        }
        Ok(())
    }

    /// Say it's here to `group` on each network, as it's due, till told to
    /// `stop`; and have `listening` hear searches there.
    fn tell_networks(&self, group: SocketAddrV4, listening: &UdpSocket, stop: &Stop) {
        let site = &*self.site;
        let clock = &site.config.clock;
        let mut told = Told::default();
        loop {
            let now = clock.now();
            let max_age = self.keeper.with(|core| core.owner.max_age());
            for address in told.due(&site.networks(), now, max_age) {
                // Joined already, but the first time.
                if let Err(err) = listening.join_multicast_v4(group.ip(), &address) {
                    log::trace!("dlna receiver: joining on {address}: {err}");
                }
                let kinds = ssdp::kinds(&site.config.udn).into_iter();
                let adverts: Vec<String> = kinds
                    .map(|kind| ssdp::alive(&site.advert(kind, address.into(), max_age)))
                    .collect();
                site.multicast(group, address, &adverts);
            }
            if clock.wait_until(now + LOOK, stop) {
                return;
            }
        }
    }

    /// Answer the searches `socket` hears till told to `stop`.
    fn hear_searches(&self, socket: &UdpSocket, stop: &Stop) {
        let mut buffer = [0; 8 * 1024];
        while !stop.stopped() {
            // None in a while, or a datagram the last answer couldn't
            // reach: either way it goes on.
            let Ok((n, from)) = socket.recv_from(&mut buffer) else {
                continue;
            };
            if let Some(Message::Search { target }) = Message::parse(&buffer[..n])
                && !stop.stopped()
                && let Err(err) = self.answer_search(&target, from)
            {
                log::debug!("dlna receiver: answering {from}'s search: {err}");
            }
        }
    }
}

/// The announcement of a receiver. Other programs can find the receiver until
/// this value is dropped.
pub struct Announced {
    site: Arc<Site>,
    stop: Arc<Stop>,
    /// The group it tells, SSDP's, and the thread that does.
    telling: Option<(SocketAddrV4, JoinHandle<()>)>,
    /// Where it hears searches, when it's not SSDP's group.
    #[cfg(any(test, feature = "fake"))]
    hearing: Option<(SocketAddr, JoinHandle<()>)>,
}

impl Announced {
    /// Told of to `group`, SSDP's but in a test.
    pub(crate) fn start<K: Keeper>(serving: &Serving<K>, group: SocketAddrV4) -> io::Result<Self> {
        let listening = group_listener(Ipv4Addr::UNSPECIFIED.into(), group.port())?;
        listening.set_read_timeout(Some(TICK))?;
        let stop = Arc::new(Stop::default());
        let _ = hear(serving, listening.try_clone()?, &stop)?;
        let telling = thread::Builder::new().name("dlna announce".into()).spawn({
            let serving = serving.clone();
            let stop = Arc::clone(&stop);
            move || serving.tell_networks(group, &listening, &stop)
        });
        let telling = telling.inspect_err(|_| stop.stop())?;
        Ok(Self {
            site: Arc::clone(&serving.site),
            stop,
            telling: Some((group, telling)),
            #[cfg(any(test, feature = "fake"))]
            hearing: None,
        })
    }

    /// Answering searches sent straight to a port of its own, at the
    /// receiver's address, and telling no network: a test's.
    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn apart<K: Keeper>(serving: &Serving<K>) -> io::Result<Self> {
        let mut at = serving.site.address;
        at.set_port(0);
        let socket = UdpSocket::bind(at)?;
        let searched = socket.local_addr()?;
        let stop = Arc::new(Stop::default());
        let hearing = hear(serving, socket, &stop)?;
        Ok(Self {
            site: Arc::clone(&serving.site),
            stop,
            telling: None,
            hearing: Some((searched, hearing)),
        })
    }

    /// Where it answers searches, apart.
    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn searched_at(&self) -> Option<SocketAddr> {
        self.hearing.as_ref().map(|(at, _)| *at)
    }

    /// Say straight to `to` that it's here for `max_age`, or, with none, that
    /// it's gone.
    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn tell(&self, max_age: Option<Duration>, to: SocketAddr) -> io::Result<()> {
        let from = self.site.facing(to)?;
        let told = match max_age {
            Some(max_age) => ssdp::alive(&self.site.advert(MEDIA_RENDERER, from.ip(), max_age)),
            None => ssdp::byebye(&self.site.config.udn, MEDIA_RENDERER),
        };
        UdpSocket::bind(from)?.send_to(told.as_bytes(), to)?;
        Ok(())
    }
}

/// A thread answering the searches `socket` hears.
fn hear<K: Keeper>(
    serving: &Serving<K>,
    socket: UdpSocket,
    stop: &Arc<Stop>,
) -> io::Result<JoinHandle<()>> {
    let serving = serving.clone();
    let stop = Arc::clone(stop);
    thread::Builder::new()
        .name("dlna searched".into())
        .spawn(move || serving.hear_searches(&socket, &stop))
}

impl Drop for Announced {
    fn drop(&mut self) {
        self.stop.stop();
        #[cfg(any(test, feature = "fake"))]
        self.site.config.clock.wake();
        if let Some((group, telling)) = self.telling.take() {
            // Done first, so it doesn't say it's here once it's said to be
            // gone.
            let _ = telling.join();
            self.site.say_byebye(group);
        }
        // Woken by a datagram, as nothing else comes.
        #[cfg(any(test, feature = "fake"))]
        if let Some((at, hearing)) = self.hearing.take() {
            let mut from = at;
            from.set_port(0);
            let _ = UdpSocket::bind(from).and_then(|socket| socket.send_to(&[], at));
            let _ = hearing.join();
        }
    }
}

#[cfg(test)]
#[path = "tests/announce.rs"]
mod tests;
