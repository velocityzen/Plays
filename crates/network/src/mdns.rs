//! Finding devices over mDNS: browsing for one or more service types, and
//! the devices their records make; and advertising a service of this
//! computer's own (`Advert`). A device may have a record of each
//! type, which its id puts together; the newest of each is the one that
//! counts. Anyone on the network can claim any id, so records of an id at
//! addresses the first heard of doesn't have make a device of their own,
//! till the first's are gone. What a protocol makes of the records is its
//! `Protocol`. And announcing services, as a device does (`Announced`).

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent, ServiceInfo, instance_name_unescaped};

use crate::events::{Events, Receiver, events};
use crate::room::{Heard, Room, room};
use crate::{Found, claimed, lock};

/// A service record as mDNS gives it, resolved.
#[derive(Clone, PartialEq, Debug)]
pub struct Record {
    /// The instance name, unescaped.
    pub instance: String,
    pub addresses: Vec<IpAddr>,
    pub port: u16,
    pub txt: HashMap<String, String>,
}

impl Record {
    /// A TXT property, empty or not.
    pub fn txt(&self, key: &str) -> Option<&str> {
        self.txt.get(key).map(String::as_str)
    }

    /// The addresses to try it at: IPv4 first, each kind in order.
    pub fn socket_addresses(&self) -> Vec<SocketAddr> {
        let mut addresses: Vec<SocketAddr> = self
            .addresses
            .iter()
            .map(|ip| SocketAddr::new(*ip, self.port))
            .collect();
        addresses.sort_by_key(|address| (address.is_ipv6(), *address));
        addresses.dedup();
        addresses
    }
}

/// What a protocol browses for, and makes of the records it finds.
pub trait Protocol: 'static {
    type Device: Clone + PartialEq + fmt::Debug + Send;

    /// For logs and the browsing threads' names.
    const NAME: &'static str;
    /// The service types browsed, as `_googlecast._tcp.local.`; records
    /// are told apart by their index here.
    const SERVICES: &'static [&'static str];

    /// The id of the device a record of the `service`th type is for.
    fn id(service: usize, record: &Record) -> Option<String>;

    /// The device that the newest record of each service type for one id
    /// make, in the order of `SERVICES`; `None` where it has none.
    fn device(records: &[Option<&Record>]) -> Option<Self::Device>;

    /// `device`, which claims the id of one heard of first at other
    /// addresses, as `id`, so it's kept apart from it.
    fn claiming(device: Self::Device, id: &str) -> Self::Device;
}

/// A record kept: when it was first resolved and last, so a device's
/// newest wins and the first claim to an id keeps it.
#[derive(Clone)]
struct Kept {
    first: u64,
    newest: u64,
    record: Record,
}

impl Heard for Kept {
    type Last = u64;

    fn last(&self) -> u64 {
        self.newest
    }

    fn is_at(&self, ip: IpAddr) -> bool {
        self.record.addresses.contains(&ip)
    }
}

/// The records found and the devices they make: of each type, as many as
/// `room` says at most.
pub struct Directory<P: Protocol> {
    resolutions: u64,
    /// Each service type's records, by full name.
    records: Vec<HashMap<String, Kept>>,
    /// The devices, by the id they're kept as: their own, or for one
    /// claiming another's, [`claimed`]'s.
    devices: BTreeMap<String, P::Device>,
    /// What each id's devices are kept as.
    claims: HashMap<String, Vec<String>>,
    /// Whether records at loopback are kept, as on this computer's
    /// loopback alone, where nothing else is.
    keeps_loopback: bool,
}

impl<P: Protocol> Default for Directory<P> {
    fn default() -> Self {
        Self {
            resolutions: 0,
            records: vec![HashMap::new(); P::SERVICES.len()],
            devices: BTreeMap::new(),
            claims: HashMap::new(),
            keeps_loopback: false,
        }
    }
}

/// The records of one id at addresses they share, as `SERVICES` orders
/// them: the newest of each type, and the addresses all of them are at.
struct Claim<'a> {
    addresses: Vec<IpAddr>,
    newest: Vec<Option<(u64, &'a Record)>>,
}

impl<P: Protocol> Directory<P> {
    /// A record of the `service`th type resolved, new or again. Its
    /// loopback addresses are left out, but on this computer's loopback
    /// alone: what's cast to one would go to whatever listens there on this
    /// computer. A record with no others is taken as gone.
    pub fn resolved(
        &mut self,
        service: usize,
        fullname: String,
        mut record: Record,
    ) -> Vec<Found<P::Device>> {
        let keeps_loopback = self.keeps_loopback;
        record
            .addresses
            .retain(|ip| (keeps_loopback || !ip.is_loopback()) && !ip.is_unspecified());
        if record.addresses.is_empty() {
            return self.removed(service, &fullname);
        }
        let (Some(id), Some(records)) = (P::id(service, &record), self.records.get_mut(service))
        else {
            return Vec::new();
        };
        let mut made_room = None;
        if !records.contains_key(&fullname) {
            match room(records, &record.addresses) {
                Room::Free => {}
                Room::Of(oldest) => {
                    log::debug!("{}: {oldest} makes room for {fullname}", P::NAME);
                    let kept = records.remove(&oldest);
                    made_room = kept.and_then(|kept| P::id(service, &kept.record));
                }
                Room::None(ip) => {
                    log::debug!("{}: too many records at {ip}; not {fullname}", P::NAME);
                    return Vec::new();
                }
            }
        }
        self.resolutions += 1;
        let resolution = self.resolutions;
        let (first, before) = match records.get(&fullname) {
            Some(kept) => (kept.first, P::id(service, &kept.record)),
            None => (resolution, None),
        };
        records.insert(
            fullname,
            Kept {
                first,
                newest: resolution,
                record,
            },
        );
        let mut found = Vec::new();
        // The device of the record that made room, and the one a record
        // that now names another leaves.
        for old in [made_room, before] {
            if let Some(old) = old.filter(|old| *old != id) {
                found.extend(self.refresh(&old));
            }
        }
        found.extend(self.refresh(&id));
        found
    }

    /// A record of the `service`th type gone.
    pub fn removed(&mut self, service: usize, fullname: &str) -> Vec<Found<P::Device>> {
        let Some(kept) = self
            .records
            .get_mut(service)
            .and_then(|records| records.remove(fullname))
        else {
            return Vec::new();
        };
        match P::id(service, &kept.record) {
            Some(id) => self.refresh(&id),
            None => Vec::new(),
        }
    }

    /// The devices, by id.
    pub fn devices(&self) -> Vec<P::Device> {
        self.devices.values().cloned().collect()
    }

    /// Make the devices claiming `id` again from their records, saying
    /// what changed.
    fn refresh(&mut self, id: &str) -> Vec<Found<P::Device>> {
        let made: Vec<(String, P::Device)> = self
            .claims_of(id)
            .iter()
            .filter_map(|claim| {
                let newest: Vec<Option<&Record>> = claim
                    .newest
                    .iter()
                    .map(|newest| newest.map(|(_, record)| record))
                    .collect();
                Some((P::device(&newest)?, claim.addresses.clone()))
            })
            .enumerate()
            .map(|(n, (device, addresses))| {
                if n == 0 {
                    return (id.to_owned(), device);
                }
                // IPv4's first, as it's what's tried first.
                let address = addresses
                    .iter()
                    .min_by_key(|address| (address.is_ipv6(), **address))
                    .copied()
                    .expect("a claim is at an address");
                let kept_as = claimed(id, address);
                let device = P::claiming(device, &kept_as);
                (kept_as, device)
            })
            .collect();
        let before = self.claims.remove(id).unwrap_or_default();
        let mut found = Vec::new();
        for kept_as in &before {
            if !made.iter().any(|(made, _)| made == kept_as) {
                found.extend(self.devices.remove(kept_as).map(Found::Removed));
            }
        }
        for (kept_as, device) in &made {
            match self.devices.insert(kept_as.clone(), device.clone()) {
                Some(old) if old == *device => {}
                Some(_) => found.push(Found::Changed(device.clone())),
                None => found.push(Found::Added(device.clone())),
            }
        }
        if !made.is_empty() {
            self.claims.insert(
                id.to_owned(),
                made.into_iter().map(|(kept_as, _)| kept_as).collect(),
            );
        }
        found
    }

    /// The records of `id`, in claims: each goes with the first heard of
    /// at an address it's at, so a host's records of each type make one
    /// device, as its addresses change, and another host's another.
    fn claims_of(&self, id: &str) -> Vec<Claim<'_>> {
        let mut records: Vec<(usize, &Kept)> = self
            .records
            .iter()
            .enumerate()
            .flat_map(|(service, records)| records.values().map(move |kept| (service, kept)))
            .filter(|(service, kept)| P::id(*service, &kept.record).as_deref() == Some(id))
            .collect();
        records.sort_by_key(|(service, kept)| (kept.first, *service));
        let mut claims: Vec<Claim<'_>> = Vec::new();
        for (service, kept) in records {
            let addresses = &kept.record.addresses;
            let at = claims
                .iter()
                .position(|claim| claim.addresses.iter().any(|ip| addresses.contains(ip)));
            let claim = match at {
                Some(at) => &mut claims[at],
                None => {
                    claims.push(Claim {
                        addresses: Vec::new(),
                        newest: vec![None; P::SERVICES.len()],
                    });
                    claims.last_mut().expect("just pushed")
                }
            };
            for ip in addresses {
                if !claim.addresses.contains(ip) {
                    claim.addresses.push(*ip);
                }
            }
            if claim.newest[service].is_none_or(|(newest, _)| newest < kept.newest) {
                claim.newest[service] = Some((kept.newest, &kept.record));
            }
        }
        claims
    }
}

/// Why browsing didn't start.
#[derive(Debug)]
pub enum Error {
    /// mDNS itself.
    Mdns(mdns_sd::Error),
    /// A thread to browse on.
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Mdns(err) => write!(f, "{err}"),
            Self::Io(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for Error {}

/// Why advertising didn't start, or an advert didn't change.
#[derive(Debug)]
pub enum AdvertError {
    /// mDNS itself.
    Mdns(mdns_sd::Error),
    /// What an advert can't carry, as this says: a TXT entry that's too
    /// long, or a key that's empty, not printable ASCII, has `=` or is
    /// given twice.
    Txt(String),
}

impl fmt::Display for AdvertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Mdns(err) => write!(f, "{err}"),
            Self::Txt(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for AdvertError {}

/// A browser, and the channel what it finds comes over.
type Started<P> = (Browser<P>, Receiver<Found<<P as Protocol>::Device>>);

/// Finds devices in the background, as they come and go: a thread for
/// each service type.
pub struct Browser<P: Protocol> {
    daemon: ServiceDaemon,
    directory: Arc<Mutex<Directory<P>>>,
    threads: Vec<JoinHandle<()>>,
}

impl<P: Protocol> Browser<P> {
    /// Start looking; what's found comes over the channel too, as long as
    /// it's read.
    pub fn start() -> Result<Started<P>, Error> {
        Self::start_with(mdns_sd::MDNS_PORT, false)
    }

    /// As `start`, with mDNS on `port`, and on this computer's loopback
    /// alone, where what's found there is kept: a test's, which only those
    /// on it hear, and which no firewall holds back.
    pub fn start_on(port: u16) -> Result<Started<P>, Error> {
        Self::start_with(port, true)
    }

    /// As `start`, with mDNS on `port`, and on loopback alone if `here`.
    fn start_with(port: u16, here: bool) -> Result<Started<P>, Error> {
        let daemon = ServiceDaemon::new_with_port(port).map_err(Error::Mdns)?;
        // Past the most waiting, news is let go of, as `devices` says how
        // they are.
        let (sender, receiver) = events();
        let directory = Directory {
            keeps_loopback: here,
            ..Directory::default()
        };
        // Dropped partway, it stops what it started.
        let mut browser = Self {
            daemon,
            directory: Arc::new(Mutex::new(directory)),
            threads: Vec::new(),
        };
        if here {
            on_loopback_alone(&browser.daemon)?;
        }
        for (service, kind) in P::SERVICES.iter().enumerate() {
            let events = browser.daemon.browse(kind).map_err(Error::Mdns)?;
            let directory = Arc::clone(&browser.directory);
            let sender = sender.clone();
            // `chromecast browse`, or with more than one type, `airplay
            // browse _raop._tcp.local.`.
            let name = match P::SERVICES {
                [_] => format!("{} browse", P::NAME),
                _ => format!("{} browse {kind}", P::NAME),
            };
            let thread = thread::Builder::new()
                .name(name)
                .spawn(move || watch(events.iter(), service, &directory, &sender))
                .map_err(Error::Io)?;
            browser.threads.push(thread);
        }
        Ok((browser, receiver))
    }

    /// The devices found so far, by id.
    pub fn devices(&self) -> Vec<P::Device> {
        lock(&self.directory).devices()
    }
}

impl<P: Protocol> Drop for Browser<P> {
    fn drop(&mut self) {
        // Ends the browse channels, and with them the threads.
        let _ = self.daemon.shutdown();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// Have `daemon` go on this computer's IPv4 loopback alone.
fn on_loopback_alone(daemon: &ServiceDaemon) -> Result<(), Error> {
    daemon
        .disable_interface(IfKind::All)
        .and_then(|()| daemon.enable_interface(IfKind::LoopbackV4))
        .map_err(Error::Mdns)
}

/// A service a device announces: its type, as `_airplay._tcp.local.`, the
/// name of this instance of it, the port it takes it at, and its TXT
/// record.
#[derive(Clone, PartialEq, Debug)]
pub struct Service {
    pub kind: String,
    pub instance: String,
    pub port: u16,
    pub txt: Vec<(String, String)>,
}

/// Services announced over mDNS till dropped, then said to be gone, at
/// every IPv4 address of this computer's networks, as they change: where
/// the devices here listen.
pub struct Announced {
    daemon: ServiceDaemon,
}

impl Announced {
    /// Announce `services` of a device whose addresses go by `host`, as
    /// `playcast-021122.local.`: a name of its own, as this computer's is
    /// its own responder's.
    pub fn start(host: &str, services: &[Service]) -> Result<Self, Error> {
        Self::start_with(mdns_sd::MDNS_PORT, false, host, services)
    }

    /// As `start`, with mDNS on `port`, and on this computer's loopback
    /// alone, at its loopback address: a test's, which only those on it
    /// hear, and which no firewall holds back.
    pub fn start_on(port: u16, host: &str, services: &[Service]) -> Result<Self, Error> {
        Self::start_with(port, true, host, services)
    }

    /// As `start`, with mDNS on `port`, and on loopback alone if `here`.
    fn start_with(port: u16, here: bool, host: &str, services: &[Service]) -> Result<Self, Error> {
        let daemon = ServiceDaemon::new_with_port(port).map_err(Error::Mdns)?;
        // Dropped partway, it says what it announced is gone, and stops.
        let announced = Self { daemon };
        announced
            .daemon
            .disable_interface(IfKind::IPv6)
            .map_err(Error::Mdns)?;
        if here {
            on_loopback_alone(&announced.daemon)?;
        }
        for service in services {
            let info = ServiceInfo::new(
                &service.kind,
                &service.instance,
                host,
                "",
                service.port,
                service.txt.as_slice(),
            )
            .map_err(Error::Mdns)?
            .enable_addr_auto();
            announced.daemon.register(info).map_err(Error::Mdns)?;
        }
        Ok(announced)
    }
}

impl Drop for Announced {
    fn drop(&mut self) {
        // Stopping, it says each is gone, as devices hearing it then forget
        // it.
        if let Ok(stopped) = self.daemon.shutdown() {
            let _ = stopped.recv();
        }
    }
}

/// The longest TXT entry, `key=value`: its length goes in a byte.
const MOST_IN_A_TXT_ENTRY: usize = 255;

/// A service of this computer's, advertised over mDNS with its TXT record
/// at each of its addresses on the network, so those browsing find it:
/// till it's let go of, which withdraws it.
pub struct Advert {
    daemon: ServiceDaemon,
    /// What its hosts are named after, as `plays-3f2a.local.`: its own, as
    /// an advert withdrawn withdraws its host's addresses.
    host: String,
    service: Service,
    /// What it's advertised as, to withdraw.
    fullname: String,
}

/// An advert, a service's or a test's stand-in for one, till it's let go
/// of, which withdraws it.
pub trait Advertised {
    /// Shown as `instance` from now on: those browsing are told the one
    /// before is gone, and of this.
    fn rename(&mut self, instance: &str) -> Result<(), AdvertError>;

    /// Its TXT record from now on, which those browsing are told of. One
    /// it can't carry is refused, and the one before stays.
    fn set_txt(&mut self, txt: &[(&str, &str)]) -> Result<(), AdvertError>;
}

impl Advert {
    /// Advertise `service`, its addresses going by a name of their own
    /// after `host`. A TXT record it can't carry is refused.
    pub fn start(host: &str, service: Service) -> Result<Self, AdvertError> {
        checked(&service.txt)?;
        let daemon = ServiceDaemon::new().map_err(AdvertError::Mdns)?;
        let fullname = register(&daemon, host, &service, Probe::First)?;
        Ok(Self {
            daemon,
            host: host.to_owned(),
            service,
            fullname,
        })
    }
}

impl Advertised for Advert {
    fn set_txt(&mut self, txt: &[(&str, &str)]) -> Result<(), AdvertError> {
        let txt = checked(txt)?;
        if txt != self.service.txt {
            let service = Service {
                txt,
                ..self.service.clone()
            };
            register(&self.daemon, &self.host, &service, Probe::Held)?;
            self.service = service;
        }
        Ok(())
    }

    fn rename(&mut self, instance: &str) -> Result<(), AdvertError> {
        if instance == self.service.instance {
            return Ok(());
        }
        let service = Service {
            instance: instance.to_owned(),
            ..self.service.clone()
        };
        // First, as a name in another case is the same one to mDNS: after,
        // it would be the new one that's withdrawn.
        withdraw(&self.daemon, &self.fullname);
        let fullname = register(&self.daemon, &self.host, &service, Probe::First)?;
        self.service = service;
        self.fullname = fullname;
        Ok(())
    }
}

impl Drop for Advert {
    fn drop(&mut self) {
        // Shut down, mDNS withdraws what it advertises: waited for, so
        // it's withdrawn once the advert is let go of.
        if let Ok(done) = self.daemon.shutdown() {
            let _ = done.recv();
        }
    }
}

/// `txt`, if mDNS carries it as it is: not cut short, nor one of two
/// entries of a key left out.
fn checked<K: AsRef<str>, V: AsRef<str>>(
    txt: &[(K, V)],
) -> Result<Vec<(String, String)>, AdvertError> {
    let mut keys = Vec::new();
    for (key, value) in txt {
        let (key, value) = (key.as_ref(), value.as_ref());
        if key.is_empty()
            || !key
                .bytes()
                .all(|byte| (0x20..0x7f).contains(&byte) && byte != b'=')
        {
            return Err(AdvertError::Txt(format!(
                "the TXT key {key:?} isn't printable ASCII without ="
            )));
        }
        let length = key.len() + 1 + value.len();
        if length > MOST_IN_A_TXT_ENTRY {
            return Err(AdvertError::Txt(format!(
                "the TXT entry {key} is {length} bytes, past the {MOST_IN_A_TXT_ENTRY} it can be"
            )));
        }
        // Keys are the same whatever their case, and only the first of a
        // key counts.
        let key = key.to_ascii_lowercase();
        if keys.contains(&key) {
            return Err(AdvertError::Txt(format!(
                "the TXT key {key} is given twice"
            )));
        }
        keys.push(key);
    }
    Ok(txt
        .iter()
        .map(|(key, value)| (key.as_ref().to_owned(), value.as_ref().to_owned()))
        .collect())
}

/// Whether a name is asked for on the network before it's advertised.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Probe {
    /// A name not held yet is: one another has is advertised as another,
    /// as `Name (2)`.
    First,
    /// One held, its records changed, isn't. Asked for, it would be heard
    /// as its own records from before, which differ, and taken for
    /// another's.
    Held,
}

/// Advertise `service` on `daemon`, its addresses going by a name after
/// `host`, or again with another TXT record: what it's advertised as.
fn register(
    daemon: &ServiceDaemon,
    host: &str,
    service: &Service,
    probe: Probe,
) -> Result<String, AdvertError> {
    let info = service_info(host, service, probe)?;
    let fullname = info.get_fullname().to_owned();
    daemon.register(info).map_err(AdvertError::Mdns)?;
    Ok(fullname)
}

/// The name the addresses of `instance` go by, as
/// `plays-3f2a-5d41402abc4b2a76.local.` after `plays-3f2a.local.`. Each
/// instance has its own, as one withdrawn takes its host's addresses with
/// it, which would leave the one it's renamed to without. It's always the
/// same one, or an instance renamed back would hear the goodbye to its host
/// from before, and take it for another's.
fn host_of(host: &str, instance: &str) -> String {
    let mut hasher = DefaultHasher::new();
    // Names are the same whatever their case.
    instance.to_lowercase().hash(&mut hasher);
    let (name, domain) = host.split_once('.').unwrap_or((host, ""));
    format!("{name}-{:016x}.{domain}", hasher.finish())
}

/// What mDNS advertises `service` as, at each of this computer's
/// addresses, which go by a name after `host`.
fn service_info(host: &str, service: &Service, probe: Probe) -> Result<ServiceInfo, AdvertError> {
    let mut info = ServiceInfo::new(
        &service.kind,
        &service.instance,
        &host_of(host, &service.instance),
        "",
        service.port,
        service.txt.as_slice(),
    )
    .map_err(AdvertError::Mdns)?
    .enable_addr_auto();
    info.set_requires_probe(probe == Probe::First);
    Ok(info)
}

/// Tell those browsing that `fullname` is gone, and wait till it's said.
fn withdraw(daemon: &ServiceDaemon, fullname: &str) {
    if let Ok(said) = daemon.unregister(fullname) {
        let _ = said.recv();
    }
}

/// Keep `directory` as `events` of the `service`th type say, till they
/// end, telling `sender` what's found.
fn watch<P: Protocol>(
    events: impl IntoIterator<Item = ServiceEvent>,
    service: usize,
    directory: &Mutex<Directory<P>>,
    sender: &Events<Found<P::Device>>,
) {
    for event in events {
        let found = match event {
            ServiceEvent::ServiceResolved(resolved) => {
                let record = Record {
                    instance: instance_name_unescaped(&resolved.fullname),
                    addresses: resolved
                        .addresses
                        .iter()
                        .map(mdns_sd::ScopedIp::to_ip_addr)
                        .collect(),
                    port: resolved.port,
                    txt: resolved
                        .txt_properties
                        .iter()
                        .map(|property| (property.key().to_owned(), property.val_str().to_owned()))
                        .collect(),
                };
                lock(directory).resolved(service, resolved.fullname.clone(), record)
            }
            ServiceEvent::ServiceRemoved(_, fullname) => {
                lock(directory).removed(service, &fullname)
            }
            _ => Vec::new(),
        };
        for found in found {
            log::debug!("{}: {found:?}", P::NAME);
            sender.send(found);
        }
    }
}

#[cfg(test)]
#[path = "tests/mdns_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/mdns.rs"]
mod tests;
