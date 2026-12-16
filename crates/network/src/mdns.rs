//! Finding devices over mDNS: browsing for one or more service types, and
//! the devices their records make; and advertising a service of this
//! computer's own (`Advert`). A device may have a record of each
//! type, which its id puts together; the newest of each is the one that
//! counts. Anyone on the network can claim any id, so records of an id at
//! addresses the first heard of doesn't have make a device of their own,
//! till the first's are gone. What a protocol makes of the records is its
//! `Protocol`.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo, instance_name_unescaped};

use crate::events::{Events, Receiver, events};
use crate::{Found, claimed, lock};

/// The most records of a type kept: past it, the one resolved longest ago
/// makes room for a new one, so a network sending without end can't fill
/// memory, nor records it keeps sending keep out a device that comes
/// later.
const MOST_KEPT: usize = 256;
/// The most records of a type kept at any one address: past it, new ones
/// there are left out, so one host claiming many can't fill the room
/// other devices need.
const MOST_AT_ONE: usize = 16;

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

/// The records found and the devices they make.
pub struct Directory<P: Protocol> {
    resolutions: u64,
    /// Each service type's records, by full name.
    records: Vec<HashMap<String, Kept>>,
    /// The devices, by the id they're kept as: their own, or for one
    /// claiming another's, [`claimed`]'s.
    devices: BTreeMap<String, P::Device>,
    /// What each id's devices are kept as.
    claims: HashMap<String, Vec<String>>,
}

impl<P: Protocol> Default for Directory<P> {
    fn default() -> Self {
        Self {
            resolutions: 0,
            records: vec![HashMap::new(); P::SERVICES.len()],
            devices: BTreeMap::new(),
            claims: HashMap::new(),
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
    /// loopback addresses are left out: what's cast to one would go to
    /// whatever listens there on this computer. A record with no others
    /// is taken as gone.
    pub fn resolved(
        &mut self,
        service: usize,
        fullname: String,
        mut record: Record,
    ) -> Vec<Found<P::Device>> {
        record
            .addresses
            .retain(|ip| !ip.is_loopback() && !ip.is_unspecified());
        if record.addresses.is_empty() {
            return self.removed(service, &fullname);
        }
        let (Some(id), Some(records)) = (P::id(service, &record), self.records.get_mut(service))
        else {
            return Vec::new();
        };
        let mut made_room = None;
        if !records.contains_key(&fullname) {
            let at = |ip: &IpAddr| {
                records
                    .values()
                    .filter(|kept| kept.record.addresses.contains(ip))
                    .count()
            };
            if let Some(ip) = record.addresses.iter().find(|ip| at(ip) >= MOST_AT_ONE) {
                log::debug!("{}: {MOST_AT_ONE} records at {ip}; not {fullname}", P::NAME);
                return Vec::new();
            }
            if records.len() >= MOST_KEPT {
                let oldest = records
                    .iter()
                    .min_by_key(|(_, kept)| kept.newest)
                    .map(|(name, _)| name.clone());
                made_room = oldest.and_then(|name| {
                    log::debug!("{}: {MOST_KEPT} records kept; {name} makes room", P::NAME);
                    let kept = records.remove(&name)?;
                    P::id(service, &kept.record)
                });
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
        let daemon = ServiceDaemon::new().map_err(Error::Mdns)?;
        // Past the most waiting, news is let go of, as `devices` says how
        // they are.
        let (sender, receiver) = events();
        // Dropped partway, it stops what it started.
        let mut browser = Self {
            daemon,
            directory: Arc::default(),
            threads: Vec::new(),
        };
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

/// The longest TXT entry, `key=value`: its length goes in a byte.
const MOST_IN_A_TXT_ENTRY: usize = 255;

/// A service of this computer's, as an `Advert` has it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Service {
    /// Its type, as `_plays._tcp.local.`.
    pub kind: String,
    /// The name it's shown by.
    pub instance: String,
    /// The label its addresses go by, as `plays-3f2a`, under `.local.`:
    /// its own, as an advert withdrawn withdraws its host's addresses.
    pub host: String,
    pub port: u16,
}

/// A service of this computer's, advertised over mDNS with its TXT record
/// at each of its addresses on the network, so those browsing find it:
/// till it's let go of, which withdraws it.
pub struct Advert {
    daemon: ServiceDaemon,
    service: Service,
    txt: Vec<(String, String)>,
    /// What it's advertised as, to withdraw.
    fullname: String,
}

impl Advert {
    /// Advertise `service`, with `txt`.
    pub fn start(service: Service, txt: &[(&str, &str)]) -> Result<Self, AdvertError> {
        let txt = checked(txt)?;
        let daemon = ServiceDaemon::new().map_err(AdvertError::Mdns)?;
        let fullname = register(&daemon, &service, &txt, Probe::First)?;
        Ok(Self {
            daemon,
            service,
            txt,
            fullname,
        })
    }

    pub fn service(&self) -> &Service {
        &self.service
    }

    /// Its TXT record from now on, which those browsing are told of. One
    /// it can't carry is refused, and the one before stays.
    pub fn set_txt(&mut self, txt: &[(&str, &str)]) -> Result<(), AdvertError> {
        let txt = checked(txt)?;
        if txt != self.txt {
            register(&self.daemon, &self.service, &txt, Probe::Held)?;
            self.txt = txt;
        }
        Ok(())
    }

    /// Shown as `instance` from now on: those browsing are told the one
    /// before is gone, and of this.
    pub fn rename(&mut self, instance: &str) -> Result<(), AdvertError> {
        if instance == self.service.instance {
            return Ok(());
        }
        let service = Service {
            instance: instance.to_owned(),
            ..self.service.clone()
        };
        let fullname = register(&self.daemon, &service, &self.txt, Probe::First)?;
        withdraw(&self.daemon, &self.fullname);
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
fn checked(txt: &[(&str, &str)]) -> Result<Vec<(String, String)>, AdvertError> {
    let mut keys = Vec::new();
    for (key, value) in txt {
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
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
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

/// Advertise `service` on `daemon`, or again with another TXT record: what
/// it's advertised as.
fn register(
    daemon: &ServiceDaemon,
    service: &Service,
    txt: &[(String, String)],
    probe: Probe,
) -> Result<String, AdvertError> {
    let info = service_info(service, txt, probe)?;
    let fullname = info.get_fullname().to_owned();
    daemon.register(info).map_err(AdvertError::Mdns)?;
    Ok(fullname)
}

/// What mDNS advertises `service` as, at each of this computer's
/// addresses, with `txt`.
fn service_info(
    service: &Service,
    txt: &[(String, String)],
    probe: Probe,
) -> Result<ServiceInfo, AdvertError> {
    let mut info = ServiceInfo::new(
        &service.kind,
        &service.instance,
        &format!("{}.local.", service.host),
        "",
        service.port,
        txt,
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
