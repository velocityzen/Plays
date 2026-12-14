//! Finding renderers: SSDP searches on every interface, over IPv4 and
//! IPv6, and the NOTIFYs renderers multicast as they come and go. Each
//! renderer found is read from its description; one that says byebye, or
//! isn't heard from within the max-age it gave, is dropped. An address is
//! described only so often, as an advert can be forged to point anywhere
//! on the network; and as anyone can give any UDN, one heard of at another
//! address while it's still where it was first is a renderer of its own,
//! till the first lapses. But for the same renderer's other IP version: its
//! IPv6 address while it's on IPv4, and its IPv4 address heard of about as
//! soon as its IPv6 one, as one on both is heard on both at once, or where
//! it was read over IPv4 before. How long what's found lasts, and when
//! it's searched for again, go by the browser's clock, which a test
//! steps.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use network::clock::{self, Clock};
use network::events::{Events, Receiver};
use network::{claimed, lock};
use socket2::{Domain, Protocol, SockRef, Socket, Type};

use crate::device::Device;
use crate::error::Result;
use crate::http::Url;
use crate::ssdp::{self, Advert, GROUP, GROUP_V6, MEDIA_RENDERER, Message};

/// When to search again: soon after the first, as datagrams get lost, then
/// now and then for what missed both.
#[cfg(not(test))]
const SEARCH_AGAIN: Duration = Duration::from_secs(1);
#[cfg(test)]
const SEARCH_AGAIN: Duration = Duration::from_millis(100);
const SEARCH_EVERY: Duration = Duration::from_secs(120);
/// How long renderers may wait to answer a search, in seconds.
const SEARCH_WAIT: u32 = 2;
/// How soon after a renderer's first heard of over IPv6 it may be heard
/// of over IPv4 as the same renderer: as long as it may wait to answer
/// both searches, sent at once, and a little longer.
const BOTH_WITHIN: Duration = Duration::from_secs(SEARCH_WAIT as u64 + 3);
/// How often the threads look up.
#[cfg(not(test))]
const TICK: Duration = Duration::from_millis(250);
#[cfg(test)]
const TICK: Duration = Duration::from_millis(10);

/// The most renderers kept: past it, the one heard from longest ago makes
/// room for a new one, so adverts sent without end can't keep out a
/// renderer switched on later.
const MOST_KEPT: usize = 256;
/// The most renderers kept at any one address: past it, adverts of others
/// there are let be, so one host giving many UDNs can't fill the room
/// others need. A host with many IPv6 addresses still can, for a while,
/// till those heard from longest ago make room.
const MOST_AT_ONE: usize = 16;
/// How many descriptions are read at once, and how many more may wait.
const DESCRIBERS: usize = 4;
const WAITING: usize = 64;
/// Descriptions read from one address a minute at most.
const DESCRIBED_A_MINUTE: usize = 8;
const MINUTE: Duration = Duration::from_secs(60);
/// Descriptions of one address failing in a row before it's let be, and
/// for how long.
const FAILS: u32 = 3;
const REST: Duration = Duration::from_secs(10 * 60);
/// The most addresses remembered: past it, the one asked of longest ago is
/// forgotten, so adverts pointing at addresses without end can't keep a
/// renderer switched on later from being described.
const MOST_ADDRESSES: usize = 4 * MOST_KEPT;

/// A change in what's found: a renderer added, or its description
/// changed, or gone.
pub type Found = network::Found<Device>;

struct Entry {
    /// The UDN its adverts give, which it's kept by, but for one claiming
    /// another's ([`claimed`]).
    udn: String,
    /// When it was first heard of: of those claiming a UDN, the first
    /// heard of is the one that's kept by it once the one before lapses.
    heard: Instant,
    /// When it was last heard of.
    last: Instant,
    location: String,
    /// Where its adverts came from, as `location` says: a byebye is taken
    /// only from there.
    from: Option<IpAddr>,
    /// The IPv4 address its description was last read at, which it's the
    /// same renderer back at once it's been reached over IPv6.
    v4: Option<IpAddr>,
    /// When `location` lapses, unless it's heard of again: till then it's
    /// kept over one at an IPv6 address.
    location_expires: Instant,
    expires: Instant,
    /// Once its description is read.
    device: Option<Device>,
}

impl Entry {
    /// Its device, kept as `key`: one claiming another's UDN is told apart
    /// by its id, as what it's kept as.
    fn device_as(&self, key: &str) -> Option<Device> {
        let mut device = self.device.clone()?;
        if self.udn != key {
            key.clone_into(&mut device.id);
        }
        Some(device)
    }
}

/// The renderers heard of, by the UDN their adverts give, or for another
/// claiming one, [`claimed`]'s.
#[derive(Default)]
struct Directory {
    entries: HashMap<String, Entry>,
    addresses: Addresses,
    /// What's gone to make room for others, to be told.
    made_room: Vec<Found>,
}

/// What's been asked of an address descriptions are read from.
#[derive(Default)]
struct Address {
    /// When its descriptions were asked for, in the last minute or so.
    asked: VecDeque<Instant>,
    /// How many of them failed in a row.
    failed: u32,
    /// None asked for till then, as they kept failing.
    resting: Option<Instant>,
}

impl Address {
    /// Whether it's still to be remembered at `now`: asked of in the last
    /// minute, resting, or failing lately.
    fn remembered(&self, now: Instant) -> bool {
        let since = |within| self.asked.back().is_some_and(|&asked| now < asked + within);
        self.resting.is_some_and(|until| now < until)
            || since(MINUTE)
            || (self.failed > 0 && since(REST))
    }
}

/// The addresses descriptions are read from, by IP: but this computer's
/// loopback, which can't be heard from off it.
#[derive(Default)]
struct Addresses(HashMap<IpAddr, Address>);

/// The IP address `location` is at.
fn address_of(location: &str) -> Option<IpAddr> {
    let url = Url::parse(location)?;
    url.host.split('%').next()?.parse().ok()
}

impl Addresses {
    /// Whether a description may be read from `location` at `now`; it's
    /// counted if so.
    fn may_describe(&mut self, location: &str, now: Instant) -> bool {
        let Some(address) = address_of(location) else {
            return false;
        };
        if address.is_loopback() {
            return true;
        }
        if !self.0.contains_key(&address) && self.0.len() >= MOST_ADDRESSES {
            self.forget(now);
            let oldest = self
                .0
                .iter()
                .min_by_key(|(_, at)| at.asked.back().copied())
                .map(|(address, _)| *address);
            if self.0.len() >= MOST_ADDRESSES
                && let Some(oldest) = oldest
            {
                log::debug!("dlna: {MOST_ADDRESSES} addresses described; {oldest} forgotten");
                self.0.remove(&oldest);
            }
        }
        let at = self.0.entry(address).or_default();
        if at.resting.is_some_and(|until| now < until) {
            return false;
        }
        while at.asked.front().is_some_and(|&asked| asked + MINUTE <= now) {
            at.asked.pop_front();
        }
        if at.asked.len() >= DESCRIBED_A_MINUTE {
            log::debug!("dlna: {address} described {DESCRIBED_A_MINUTE} times this minute");
            return false;
        }
        at.asked.push_back(now);
        true
    }

    /// What's remembered of the address `location` is at, if anything.
    fn at(&mut self, location: &str) -> Option<&mut Address> {
        address_of(location).and_then(|address| self.0.get_mut(&address))
    }

    /// A description read from `location`: its address's failures are
    /// forgotten.
    fn read_from(&mut self, location: &str) {
        if let Some(at) = self.at(location) {
            at.failed = 0;
            at.resting = None;
        }
    }

    /// A description from `location` not read: one failing too often in a
    /// row lets its address be for a while.
    fn failed_at(&mut self, location: &str) {
        let Some(at) = self.at(location) else {
            return;
        };
        at.failed += 1;
        if at.failed >= FAILS {
            log::debug!("dlna: {location} failed {FAILS} times; let be");
            at.failed = 0;
            at.resting = at.asked.back().map(|&asked| asked + REST);
        }
    }

    /// Those there's nothing to remember of at `now`, forgotten.
    fn forget(&mut self, now: Instant) {
        self.0.retain(|_, at| at.remembered(now));
    }
}

impl Directory {
    /// What a renderer `advert` is from is kept as: the renderer its UDN
    /// names, if it's at the address that renderer is at, or that renderer
    /// isn't anywhere now; if it's that renderer's IPv6 face while it's on
    /// IPv4; or its IPv4 face, heard of within `BOTH_WITHIN` of its being
    /// first heard of over IPv6, or where it was read over IPv4 before.
    /// Else one of its own, as any host on the network can give any UDN,
    /// over IPv4 a renderer known over IPv6 too, till that one lapses.
    fn kept_as(&self, advert: &Advert, now: Instant) -> Option<String> {
        let from = address_of(&advert.location)?;
        let Some(entry) = self.entries.get(&advert.udn) else {
            return Some(advert.udn.clone());
        };
        let (on_v6, over_v6) = (over_ipv6(&entry.location), over_ipv6(&advert.location));
        let same = entry.from == Some(from)
            || entry.location.is_empty()
            || entry.location_expires <= now
            || (over_v6 && !on_v6)
            || (!over_v6 && on_v6 && (entry.v4 == Some(from) || now < entry.heard + BOTH_WITHIN));
        Some(if same {
            advert.udn.clone()
        } else {
            claimed(&advert.udn, from)
        })
    }

    /// An advert heard; says what to describe and where from, if it's
    /// needed.
    fn alive(&mut self, advert: &Advert, now: Instant) -> Option<Described> {
        let expires = now + advert.max_age;
        let key = self.kept_as(advert, now)?;
        match self.entries.get_mut(&key) {
            Some(entry) => {
                entry.last = now;
                entry.expires = entry.expires.max(expires);
                if !advert.is_renderer() {
                    return None;
                }
                if entry.location == advert.location {
                    entry.location_expires = entry.location_expires.max(expires);
                    return None;
                }
                // A renderer on IPv4 and IPv6 both is reached over IPv4
                // while it's heard of there, not flipped between them.
                let kept = !entry.location.is_empty()
                    && entry.location_expires > now
                    && over_ipv6(&advert.location)
                    && !over_ipv6(&entry.location);
                if kept || !self.addresses.may_describe(&advert.location, now) {
                    return None;
                }
                entry.location.clone_from(&advert.location);
                entry.from = address_of(&advert.location);
                entry.location_expires = expires;
                Some((key, advert.location.clone()))
            }
            None if advert.is_renderer() => {
                // But on loopback, which can't be heard from off this
                // computer.
                let from = address_of(&advert.location);
                let there = self.entries.values().filter(|entry| entry.from == from);
                if from.is_some_and(|from| !from.is_loopback()) && there.count() >= MOST_AT_ONE {
                    log::debug!("dlna: {MOST_AT_ONE} renderers at {from:?}; not {key}");
                    return None;
                }
                if !self.addresses.may_describe(&advert.location, now) {
                    return None;
                }
                if self.entries.len() >= MOST_KEPT {
                    self.make_room();
                }
                self.entries.insert(
                    key.clone(),
                    Entry {
                        udn: advert.udn.clone(),
                        heard: now,
                        last: now,
                        location: advert.location.clone(),
                        from: address_of(&advert.location),
                        v4: None,
                        location_expires: expires,
                        expires,
                        device: None,
                    },
                );
                Some((key, advert.location.clone()))
            }
            None => None,
        }
    }

    /// The description of what's kept as `key` from `location` read, or
    /// not.
    fn described(&mut self, key: &str, location: &str, device: Result<Device>) -> Option<Found> {
        if device.is_ok() {
            self.addresses.read_from(location);
        } else {
            self.addresses.failed_at(location);
        }
        let entry = self.entries.get_mut(key)?;
        if entry.location != location {
            return None;
        }
        if device.is_ok() && !over_ipv6(location) {
            entry.v4 = address_of(location);
        }
        match device {
            Ok(device) if entry.device.as_ref() == Some(&device) => None,
            Ok(device) => {
                let found = if entry.device.is_some() {
                    Found::Changed
                } else {
                    Found::Added
                };
                entry.device = Some(device);
                entry.device_as(key).map(found)
            }
            Err(err) => {
                log::debug!("dlna: {location}: {err}");
                // Tried again when it's next heard from; one read before
                // is kept as it was meanwhile.
                if entry.device.is_some() {
                    entry.location.clear();
                } else {
                    self.entries.remove(key);
                }
                None
            }
        }
    }

    /// The description of what's kept as `key` couldn't be asked for: it
    /// is asked for again when it's next heard from.
    fn forget(&mut self, key: &str) {
        match self.entries.get_mut(key) {
            Some(entry) if entry.device.is_some() => entry.location.clear(),
            Some(_) => {
                self.entries.remove(key);
            }
            None => {}
        }
    }

    /// The renderer heard from longest ago gone, to make room for another.
    fn make_room(&mut self) {
        let oldest = self
            .entries
            .iter()
            .min_by_key(|(_, entry)| entry.last)
            .map(|(key, _)| key.clone());
        if let Some(oldest) = oldest {
            log::debug!("dlna: {MOST_KEPT} renderers kept; {oldest} makes room");
            let found = self.byebye(&oldest);
            self.made_room.extend(found);
        }
    }

    /// What's kept as `key` gone. If it was kept by its UDN, the next
    /// heard of claiming the UDN is kept by it now.
    fn byebye(&mut self, key: &str) -> Vec<Found> {
        let Some(gone) = self.entries.remove(key) else {
            return Vec::new();
        };
        let mut found: Vec<Found> = gone
            .device_as(key)
            .into_iter()
            .map(Found::Removed)
            .collect();
        if gone.udn != key {
            return found;
        }
        let next = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.udn == gone.udn)
            .min_by_key(|(_, entry)| entry.heard)
            .map(|(key, _)| key.clone());
        if let Some(next) = next
            && let Some(entry) = self.entries.remove(&next)
        {
            found.extend(entry.device_as(&next).map(Found::Removed));
            found.extend(entry.device_as(&gone.udn).map(Found::Added));
            self.entries.insert(gone.udn, entry);
        }
        found
    }

    /// A byebye for `udn` heard `from` an address: taken only from where
    /// the adverts of what it names came from, as anyone can send one.
    fn byebye_from(&mut self, udn: &str, from: IpAddr) -> Vec<Found> {
        let key = match self.entries.get(udn) {
            Some(entry) if entry.from == Some(from) => udn.to_owned(),
            _ => claimed(udn, from),
        };
        if self
            .entries
            .get(&key)
            .is_none_or(|entry| entry.from != Some(from))
        {
            log::debug!("dlna: {from} said byebye for {udn}, which isn't there");
            return Vec::new();
        }
        self.byebye(&key)
    }

    fn expire(&mut self, now: Instant) -> Vec<Found> {
        self.addresses.forget(now);
        let mut over: Vec<(bool, String)> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.expires <= now)
            .map(|(key, entry)| (entry.udn == *key, key.clone()))
            .collect();
        // Those claiming another's UDN first, so none takes the place of
        // one that lapses with it.
        over.sort();
        over.iter().flat_map(|(_, key)| self.byebye(key)).collect()
    }

    fn devices(&self) -> Vec<Device> {
        let mut devices: Vec<Device> = self
            .entries
            .iter()
            .filter_map(|(key, entry)| entry.device_as(key))
            .collect();
        devices.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        devices
    }
}

/// Where searches go, and adverts come from.
#[derive(Clone, Copy)]
enum Network {
    /// SSDP's group, on every interface.
    Multicast,
    /// One address, as a fake renderer's.
    #[cfg(any(test, feature = "fake"))]
    At(SocketAddr),
}

/// Whether a description is at an IPv6 address.
fn over_ipv6(location: &str) -> bool {
    Url::parse(location).is_some_and(|url| url.host.contains(':'))
}

/// The interfaces that are up, but this computer's own.
#[derive(Default)]
struct Interfaces {
    /// Their IPv4 addresses.
    v4: Vec<Ipv4Addr>,
    /// The indexes of those with IPv6.
    v6: Vec<u32>,
}

fn interfaces() -> Interfaces {
    let mut found = Interfaces::default();
    for interface in if_addrs::get_if_addrs().unwrap_or_default() {
        if interface.is_loopback() || !interface.is_oper_up() {
            continue;
        }
        match interface.ip() {
            IpAddr::V4(ip) => found.v4.push(ip),
            IpAddr::V6(_) => found.v6.extend(interface.index),
        }
    }
    found.v4.sort();
    found.v4.dedup();
    found.v6.sort_unstable();
    found.v6.dedup();
    found
}

/// SSDP's port on `any`, IPv4's or IPv6's, shared with whatever else
/// listens on it.
fn group_listener(any: IpAddr) -> io::Result<UdpSocket> {
    let socket = Socket::new(
        Domain::for_address(SocketAddr::new(any, 0)),
        Type::DGRAM,
        Some(Protocol::UDP),
    )?;
    if any.is_ipv6() {
        socket.set_only_v6(true)?;
    }
    socket.set_reuse_address(true)?;
    #[cfg(unix)]
    socket.set_reuse_port(true)?;
    socket.bind(&SocketAddr::new(any, GROUP.port()).into())?;
    Ok(socket.into())
}

/// When to search again: `SEARCH_AGAIN` after the first, then
/// `SEARCH_EVERY` after the last.
struct Searches {
    first: Instant,
    /// Whether the one soon after the first has been.
    again: bool,
    last: Instant,
}

impl Searches {
    /// The first at `at`.
    fn new(at: Instant) -> Self {
        Self {
            first: at,
            again: false,
            last: at,
        }
    }

    /// Whether to search again at `now`; if so, it's searched then.
    fn due(&mut self, now: Instant) -> bool {
        let due =
            (!self.again && now >= self.first + SEARCH_AGAIN) || now >= self.last + SEARCH_EVERY;
        if due {
            self.again = true;
            self.last = now;
        }
        due
    }

    /// Searched at `now`, as asked.
    fn searched(&mut self, now: Instant) {
        self.last = now;
    }
}

enum Input {
    /// A message, and the address it came from.
    Heard(Message, IpAddr),
    Described {
        /// What it's kept as.
        key: String,
        location: String,
        device: Box<Result<Device>>,
    },
    Search,
    Stop,
}

/// Where what the browsing thread takes is sent from: by its clock, as it
/// waits on them.
type Inputs = clock::Sender<Input>;

/// What the browsing thread has.
struct Browsing {
    network: Network,
    search: UdpSocket,
    /// Searching over IPv6, when this computer has it.
    search_v6: Option<UdpSocket>,
    /// SSDP's port, when it could be had.
    listen: Option<UdpSocket>,
    listen_v6: Option<UdpSocket>,
    /// The interfaces the group was joined on.
    joined: HashSet<Ipv4Addr>,
    /// The interfaces IPv6's group was joined on, by index.
    joined_v6: HashSet<u32>,
    directory: Arc<Mutex<Directory>>,
    /// Where the describers take the descriptions to read from.
    describe: mpsc::SyncSender<Described>,
    found: Events<Found>,
    /// How long what's found lasts, and when it's searched for again, go
    /// by it.
    clock: Clock,
}

/// What a renderer is kept as, and where its description is.
type Described = (String, String);

/// `DESCRIBERS` threads reading the descriptions asked for, at most
/// `WAITING` of them waiting, each read told to `inputs`. They end once
/// what's asked of them is dropped.
fn describers(inputs: &Inputs) -> io::Result<mpsc::SyncSender<Described>> {
    let (asks, asked) = mpsc::sync_channel::<Described>(WAITING);
    let asked = Arc::new(Mutex::new(asked));
    for _ in 0..DESCRIBERS {
        let asked = Arc::clone(&asked);
        let inputs = inputs.clone();
        thread::Builder::new()
            .name("dlna describe".into())
            .spawn(move || {
                loop {
                    let Ok((key, location)) = lock(&asked).recv() else {
                        return;
                    };
                    let device = Box::new(Device::describe(&location));
                    let described = Input::Described {
                        key,
                        location,
                        device,
                    };
                    if inputs.send(described).is_err() {
                        return;
                    }
                }
            })?;
    }
    Ok(asks)
}

/// Have `advert`, heard at `now`, described if it needs to be, or, with
/// too many waiting already, forget it until it's heard from again; and
/// say what's gone to make room for it.
fn ask_for(
    directory: &mut Directory,
    describe: &mpsc::SyncSender<Described>,
    advert: &Advert,
    now: Instant,
) -> Vec<Found> {
    if let Some((key, location)) = directory.alive(advert, now)
        && let Err(err) = describe.try_send((key.clone(), location))
    {
        log::debug!("dlna: {key} not described now: {err}");
        directory.forget(&key);
    }
    std::mem::take(&mut directory.made_room)
}

impl Browsing {
    /// The time now, on the browser's clock.
    fn now(&self) -> Instant {
        self.clock.now()
    }

    fn search(&mut self) {
        match self.network {
            Network::Multicast => {
                let interfaces = interfaces();
                let search = ssdp::search(MEDIA_RENDERER, SEARCH_WAIT, GROUP.into());
                for interface in &interfaces.v4 {
                    if let Some(listen) = &self.listen
                        && !self.joined.contains(interface)
                    {
                        match listen.join_multicast_v4(GROUP.ip(), interface) {
                            Ok(()) => {
                                self.joined.insert(*interface);
                            }
                            Err(err) => log::debug!("dlna: joining on {interface}: {err}"),
                        }
                    }
                    let sent = SockRef::from(&self.search)
                        .set_multicast_if_v4(interface)
                        .and_then(|()| self.search.send_to(search.as_bytes(), GROUP));
                    if let Err(err) = sent {
                        log::debug!("dlna: searching on {interface}: {err}");
                    }
                }
                let Some(socket) = &self.search_v6 else {
                    return;
                };
                let search = ssdp::search(MEDIA_RENDERER, SEARCH_WAIT, GROUP_V6.into());
                for &index in &interfaces.v6 {
                    if let Some(listen) = &self.listen_v6
                        && !self.joined_v6.contains(&index)
                    {
                        match listen.join_multicast_v6(GROUP_V6.ip(), index) {
                            Ok(()) => {
                                self.joined_v6.insert(index);
                            }
                            Err(err) => log::debug!("dlna: joining on interface {index}: {err}"),
                        }
                    }
                    let group = SocketAddrV6::new(*GROUP_V6.ip(), GROUP_V6.port(), 0, index);
                    let sent = SockRef::from(socket)
                        .set_multicast_if_v6(index)
                        .and_then(|()| socket.send_to(search.as_bytes(), group));
                    if let Err(err) = sent {
                        log::debug!("dlna: searching on interface {index}: {err}");
                    }
                }
            }
            #[cfg(any(test, feature = "fake"))]
            Network::At(address) => {
                // Straight to it, whatever group the search names.
                let search = ssdp::search(MEDIA_RENDERER, SEARCH_WAIT, GROUP.into());
                if let Err(err) = self.search.send_to(search.as_bytes(), address) {
                    log::debug!("dlna: searching at {address}: {err}");
                }
            }
        }
    }

    fn tell(&self, found: Found) {
        log::debug!("dlna: {found:?}");
        self.found.send(found);
    }

    fn heard(&self, message: Message, from: IpAddr) {
        let mut directory = lock(&self.directory);
        match message {
            Message::Alive(advert) => {
                let found = ask_for(&mut directory, &self.describe, &advert, self.now());
                drop(directory);
                for found in found {
                    self.tell(found);
                }
            }
            Message::Byebye { udn, .. } => {
                let found = directory.byebye_from(&udn, from);
                drop(directory);
                for found in found {
                    self.tell(found);
                }
            }
            Message::Search { .. } => {}
        }
    }

    /// Take what's sent as it comes, letting lapse what has and searching
    /// again if it's time after each, and every `TICK` on the browser's
    /// clock while nothing's sent; until told to stop.
    fn run(mut self, inputs: &clock::Receiver<Input>) {
        let mut now = self.now();
        let mut searches = Searches::new(now);
        self.search();
        loop {
            // A `TICK` from when it last looked, so a clock a test steps
            // meanwhile isn't missed.
            match inputs.recv_within_from(now, TICK) {
                Ok(Input::Heard(message, from)) => self.heard(message, from),
                Ok(Input::Described {
                    key,
                    location,
                    device,
                }) => {
                    let found = lock(&self.directory).described(&key, &location, *device);
                    if let Some(found) = found {
                        self.tell(found);
                    }
                }
                Ok(Input::Search) => {
                    searches.searched(self.now());
                    self.search();
                }
                Ok(Input::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            now = self.now();
            let expired = lock(&self.directory).expire(now);
            for found in expired {
                self.tell(found);
            }
            if searches.due(now) {
                self.search();
            }
        }
    }
}

/// `message`, if it came from where it says the device is: a description
/// is fetched only from the address the advert came from, not wherever it
/// points. A device at a link-local IPv6 address is reached through the
/// interface its advert came in on, which its location then says: the
/// zone it gives, if any, is its own.
fn from_its_device(message: Message, from: SocketAddr) -> Option<Message> {
    let Message::Alive(mut advert) = message else {
        return Some(message);
    };
    let mut url = Url::parse(&advert.location)?;
    let address = url.host.split('%').next().unwrap_or_default();
    if address.parse::<IpAddr>().ok()? != from.ip() {
        return None;
    }
    if let SocketAddr::V6(from) = from
        && from.ip().is_unicast_link_local()
    {
        url.host = format!("{}%{}", from.ip(), from.scope_id());
        advert.location = url.to_string();
    }
    Some(Message::Alive(advert))
}

/// Read datagrams off `socket` until `stop`.
fn hear(socket: &UdpSocket, stop: &AtomicBool, inputs: &Inputs) {
    let mut buffer = [0; 8 * 1024];
    while !stop.load(Ordering::Relaxed) {
        match socket.recv_from(&mut buffer) {
            Ok((n, from)) => {
                if let Some(message) = Message::parse(&buffer[..n]) {
                    log::trace!("dlna: from {from}: {message:?}");
                    let Some(message) = from_its_device(message, from) else {
                        log::debug!("dlna: {from} told of a description elsewhere");
                        continue;
                    };
                    if inputs.send(Input::Heard(message, from.ip())).is_err() {
                        return;
                    }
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
                log::debug!("dlna: {err}");
                thread::sleep(TICK);
            }
        }
    }
}

/// Finds renderers in the background, as they come and go.
pub struct Browser {
    directory: Arc<Mutex<Directory>>,
    inputs: Inputs,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    #[cfg(any(test, feature = "fake"))]
    listening: Option<SocketAddr>,
}

impl Browser {
    /// Start looking on every interface; what's found comes over the
    /// channel too.
    pub fn start() -> Result<(Self, Receiver<Found>)> {
        Self::start_on(Network::Multicast, Clock::system())
    }

    /// Start looking for the fake renderer that answers at `search`; the
    /// adverts it sends go to [`Self::listening_at`].
    #[cfg(any(test, feature = "fake"))]
    pub fn start_at(search: SocketAddr) -> Result<(Self, Receiver<Found>)> {
        Self::start_at_by(search, Clock::system())
    }

    /// As `start_at`, timed by `clock`: how long what's found lasts, and
    /// when it's searched for again. A test steps the clock.
    #[cfg(any(test, feature = "fake"))]
    pub fn start_at_by(search: SocketAddr, clock: Clock) -> Result<(Self, Receiver<Found>)> {
        Self::start_on(Network::At(search), clock)
    }

    /// Where adverts are heard, as the fake renderer sends them.
    #[cfg(any(test, feature = "fake"))]
    pub fn listening_at(&self) -> Option<SocketAddr> {
        self.listening
    }

    fn start_on(network: Network, clock: Clock) -> Result<(Self, Receiver<Found>)> {
        let (search, search_v6, listen, listen_v6) = match network {
            Network::Multicast => {
                let search = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
                // As UPnP asks, to cross a router or so.
                search.set_multicast_ttl_v4(2)?;
                let search_v6 = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0))
                    .inspect_err(|err| log::info!("dlna: not searching over IPv6: {err}"))
                    .ok();
                let listen = |any: IpAddr| {
                    group_listener(any)
                        .inspect_err(|err| {
                            log::warn!(
                                "dlna: no NOTIFYs to {any}, as SSDP's port can't be had: {err}"
                            );
                        })
                        .ok()
                };
                let listen_v6 = search_v6
                    .as_ref()
                    .and_then(|_| listen(Ipv6Addr::UNSPECIFIED.into()));
                (
                    search,
                    search_v6,
                    listen(Ipv4Addr::UNSPECIFIED.into()),
                    listen_v6,
                )
            }
            // Over the fake's own IP version, from its address.
            #[cfg(any(test, feature = "fake"))]
            Network::At(mut address) => {
                address.set_port(0);
                (
                    UdpSocket::bind(address)?,
                    None,
                    Some(UdpSocket::bind(address)?),
                    None,
                )
            }
        };
        #[cfg(any(test, feature = "fake"))]
        let listening = listen.as_ref().and_then(|listen| listen.local_addr().ok());
        let directory = Arc::new(Mutex::new(Directory::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (inputs, received) = clock::channel(&clock);
        let (found, receiver) = network::events::events();
        let mut threads = Vec::new();
        let sockets = [
            Some(&search),
            search_v6.as_ref(),
            listen.as_ref(),
            listen_v6.as_ref(),
        ];
        for socket in sockets.into_iter().flatten() {
            socket.set_read_timeout(Some(TICK))?;
            let socket = socket.try_clone()?;
            let stop = Arc::clone(&stop);
            let inputs = inputs.clone();
            threads.push(
                thread::Builder::new()
                    .name("dlna listen".into())
                    .spawn(move || hear(&socket, &stop, &inputs))?,
            );
        }
        let browsing = Browsing {
            network,
            search,
            search_v6,
            listen,
            listen_v6,
            joined: HashSet::new(),
            joined_v6: HashSet::new(),
            directory: Arc::clone(&directory),
            describe: describers(&inputs)?,
            found,
            clock,
        };
        threads.push(
            thread::Builder::new()
                .name("dlna browse".into())
                .spawn(move || browsing.run(&received))?,
        );
        Ok((
            Self {
                directory,
                inputs,
                stop,
                threads,
                #[cfg(any(test, feature = "fake"))]
                listening,
            },
            receiver,
        ))
    }

    /// The renderers found so far, by name.
    pub fn devices(&self) -> Vec<Device> {
        lock(&self.directory).devices()
    }

    /// Search again now, as for a list being opened.
    pub fn search(&self) {
        let _ = self.inputs.send(Input::Search);
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.inputs.send(Input::Stop);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
#[path = "tests/browser_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/browser.rs"]
mod tests;
