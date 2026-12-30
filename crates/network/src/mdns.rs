//! Finds and announces devices with mDNS.
//!
//! mDNS is a protocol where devices on a local network announce their services
//! without a central server. This module has three parts:
//!
//! - A [`Browser`] searches for one or more service types. A [`Protocol`]
//!   turns the records into devices. If a device has a record of each type,
//!   its id brings them together.
//! - An [`Advert`] announces one service of this computer.
//! - [`Announced`] announces the services of a separate device with its own
//!   host name.
//!
//! Any device can claim any id. A record with a known id but a new address
//! becomes a separate device, until the records of the first device are gone.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::marker::PhantomData;
use std::net::{IpAddr, SocketAddr};
use std::thread::{self, JoinHandle};

use flume::Selector;
use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent, ServiceInfo, instance_name_unescaped};

use crate::events::{Events, Receiver, events};
use crate::room::{Heard, Room, room};
use crate::{Found, Identified, claimed};

/// The complete record of a service.
#[derive(Clone, PartialEq, Debug)]
pub struct Record {
    /// The name of the service instance, without escape characters.
    pub instance: String,
    /// The addresses of the device.
    pub addresses: Vec<IpAddr>,
    /// The port of the service.
    pub port: u16,
    /// The properties from the TXT record.
    pub txt: HashMap<String, String>,
}

impl Record {
    /// Returns the value of a TXT property. The value can be empty.
    pub fn txt(&self, key: &str) -> Option<&str> {
        self.txt.get(key).map(String::as_str)
    }

    /// Returns the addresses to connect to, with IPv4 addresses first.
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

/// Describes how to find the devices of one protocol.
pub trait Protocol: 'static {
    /// A device of this protocol.
    ///
    /// Its id is the one that [`id`](Self::id) returns, or the one that
    /// [`claiming`](Self::claiming) gave it.
    type Device: Clone + Identified + PartialEq + fmt::Debug + Send;

    /// The name of the protocol, for log messages and thread names.
    const NAME: &'static str;
    /// The service types to search for, such as `_googlecast._tcp.local.`.
    ///
    /// Other functions identify a service type by its index in this list.
    const SERVICES: &'static [&'static str];

    /// Returns the id of the device that `record` describes.
    ///
    /// The record has the service type with the index `service`.
    fn id(service: usize, record: &Record) -> Option<String>;

    /// Builds a device from its newest record of each service type.
    ///
    /// The records are in the order of [`SERVICES`](Self::SERVICES). An entry
    /// is `None` if the device has no record of that type. Returns `None` if
    /// the records do not describe a complete device.
    fn device(records: &[Option<&Record>]) -> Option<Self::Device>;

    /// Returns `device` with the new id `id`.
    ///
    /// This separates a device from an earlier device that has the same id at
    /// other addresses.
    fn claiming(device: Self::Device, id: &str) -> Self::Device;
}

/// A record kept: when it was first resolved and last, so a device's
/// newest wins and the first claim to an id keeps it, and that id, as all
/// of them are gone through for each record resolved.
#[derive(Clone)]
struct Kept {
    first: u64,
    newest: u64,
    id: String,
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

/// The records that were found, and the devices that they describe.
///
/// The [`room`](crate::room) module limits the number of records for each
/// service type.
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
    /// Adds or updates a record of the service type with the index `service`.
    ///
    /// The loopback addresses of the record are removed, unless the search
    /// runs only on the loopback interface. A loopback address in a record
    /// from the network would point to this computer, and not to the device. A
    /// record without other addresses counts as gone.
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
                    made_room = records.remove(&oldest).map(|kept| kept.id);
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
            Some(kept) => (kept.first, Some(kept.id.clone())),
            None => (resolution, None),
        };
        records.insert(
            fullname,
            Kept {
                first,
                newest: resolution,
                id: id.clone(),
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

    /// Removes a record of the service type with the index `service`.
    pub fn removed(&mut self, service: usize, fullname: &str) -> Vec<Found<P::Device>> {
        let Some(kept) = self
            .records
            .get_mut(service)
            .and_then(|records| records.remove(fullname))
        else {
            return Vec::new();
        };
        self.refresh(&kept.id)
    }

    /// Returns the devices, sorted by id.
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
            .filter(|(_, kept)| kept.id == id)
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

/// The reason that a search or an announcement cannot start.
#[derive(Debug)]
pub enum Error {
    /// The mDNS library failed.
    Mdns(mdns_sd::Error),
    /// A thread cannot start.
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

/// The reason that an advert cannot start or change.
#[derive(Debug)]
pub enum AdvertError {
    /// The mDNS library failed.
    Mdns(mdns_sd::Error),
    /// A TXT property is not valid. Contains a description of the problem.
    ///
    /// A property must not be too long. Its key must be printable ASCII
    /// without `=`, must not be empty, and must not occur twice.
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

/// Finds the devices of one protocol in the background.
///
/// The search stops when the browser is dropped.
pub struct Browser<P: Protocol> {
    daemon: ServiceDaemon,
    /// Follows what the daemon says, until it's shut down.
    thread: Option<JoinHandle<()>>,
    protocol: PhantomData<fn() -> P>,
}

impl<P: Protocol> Browser<P> {
    /// Starts to search on all networks.
    ///
    /// The receiver gets each change, however late it reads. Keep a
    /// [`Devices`](crate::Devices) from them to have a list.
    ///
    /// # Errors
    ///
    /// Returns an error if mDNS or a thread cannot start.
    pub fn start() -> Result<Started<P>, Error> {
        Self::start_with(mdns_sd::MDNS_PORT, false)
    }

    /// Starts to search only on the loopback interface, with mDNS on `port`.
    ///
    /// Tests use this function, so that no other device hears them and no
    /// firewall stops them.
    ///
    /// # Errors
    ///
    /// Returns an error if mDNS or a thread cannot start.
    pub fn start_on(port: u16) -> Result<Started<P>, Error> {
        Self::start_with(port, true)
    }

    /// As `start`, with mDNS on `port`, and on loopback alone if `here`.
    fn start_with(port: u16, here: bool) -> Result<Started<P>, Error> {
        let daemon = ServiceDaemon::new_with_port(port).map_err(Error::Mdns)?;
        let (sender, receiver) = events();
        let directory = Directory::<P> {
            keeps_loopback: here,
            ..Directory::default()
        };
        // Dropped partway, it stops what it started.
        let mut browser = Self {
            daemon,
            thread: None,
            protocol: PhantomData,
        };
        if here {
            on_loopback_alone(&browser.daemon)?;
        }
        let said = (P::SERVICES.iter())
            .map(|kind| browser.daemon.browse(kind))
            .collect::<Result<Vec<_>, _>>()
            .map_err(Error::Mdns)?;
        let thread = thread::Builder::new()
            .name(format!("{} browse", P::NAME))
            .spawn(move || watch(Said::of(said), directory, &sender))
            .map_err(Error::Io)?;
        browser.thread = Some(thread);
        Ok((browser, receiver))
    }
}

impl<P: Protocol> Drop for Browser<P> {
    fn drop(&mut self) {
        // Ends the browse channels, and with them the thread.
        let _ = self.daemon.shutdown();
        if let Some(thread) = self.thread.take() {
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

/// A service to announce.
#[derive(Clone, PartialEq, Debug)]
pub struct Service {
    /// The service type, such as `_airplay._tcp.local.`.
    pub kind: String,
    /// The name of this instance of the service.
    pub instance: String,
    /// The port of the service.
    pub port: u16,
    /// The properties of the TXT record.
    pub txt: Vec<(String, String)>,
}

/// Services that are announced until this value is dropped.
///
/// The announcement covers all IPv4 addresses of this computer, and follows
/// them when they change.
pub struct Announced {
    daemon: ServiceDaemon,
}

impl Announced {
    /// Announces `services` under the host name `host`, such as
    /// `playcast-021122.local.`.
    ///
    /// Do not use the host name of this computer, because the operating system
    /// already announces it.
    ///
    /// # Errors
    ///
    /// Returns an error if mDNS cannot start or if a service is not valid.
    pub fn start(host: &str, services: &[Service]) -> Result<Self, Error> {
        Self::start_with(mdns_sd::MDNS_PORT, false, host, services)
    }

    /// Announces `services` only on the loopback interface, with mDNS on
    /// `port`.
    ///
    /// Tests use this function, so that no other device hears them and no
    /// firewall stops them.
    ///
    /// # Errors
    ///
    /// Returns an error if mDNS cannot start or if a service is not valid.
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
const MAX_TXT_ENTRY: usize = 255;

/// A service of this computer that is announced until this value is dropped.
pub struct Advert {
    daemon: ServiceDaemon,
    /// What its hosts are named after, as `plays-3f2a.local.`: its own, as
    /// an advert withdrawn withdraws its host's addresses.
    host: String,
    service: Service,
    /// What it's advertised as, to withdraw.
    fullname: String,
}

/// An announced service that can change its name and its properties.
///
/// A test can implement this trait in place of [`Advert`]. An implementation
/// withdraws the service when it is dropped.
pub trait Advertised {
    /// Changes the name of the service to `instance`. Other devices see the
    /// old name go away and the new one appear.
    ///
    /// # Errors
    ///
    /// Returns an error if mDNS does not accept the change.
    fn rename(&mut self, instance: &str) -> Result<(), AdvertError>;

    /// Replaces the properties of the TXT record.
    ///
    /// # Errors
    ///
    /// Returns [`AdvertError::Txt`] if a property is not valid. The old
    /// properties stay in that case.
    fn set_txt(&mut self, txt: &[(&str, &str)]) -> Result<(), AdvertError>;
}

impl Advert {
    /// Announces `service`. The host name starts with `host`, and a unique
    /// part is added to it.
    ///
    /// # Errors
    ///
    /// Returns [`AdvertError::Txt`] if the TXT record is not valid. Returns
    /// [`AdvertError::Mdns`] if mDNS cannot start.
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
        if length > MAX_TXT_ENTRY {
            return Err(AdvertError::Txt(format!(
                "the TXT entry {key} is {length} bytes, past the {MAX_TXT_ENTRY} it can be"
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

/// What a daemon says of each service type it browses, with the type's index
/// in `SERVICES`, as it comes; until it says no more of any.
struct Said(Vec<(usize, mdns_sd::Receiver<ServiceEvent>)>);

impl Said {
    /// Of all types, as `SERVICES` orders them.
    fn of(said: Vec<mdns_sd::Receiver<ServiceEvent>>) -> Self {
        Self(said.into_iter().enumerate().collect())
    }
}

impl Iterator for Said {
    type Item = (usize, ServiceEvent);

    fn next(&mut self) -> Option<Self::Item> {
        while !self.0.is_empty() {
            let any = self.0.iter().fold(Selector::new(), |any, (service, said)| {
                any.recv(said, |event| (*service, event.ok()))
            });
            match any.wait() {
                (service, Some(event)) => return Some((service, event)),
                (ended, None) => self.0.retain(|(service, _)| *service != ended),
            }
        }
        None
    }
}

/// Keep `directory` as `events`, each of a service type, say, till they end,
/// telling `sender` what's found.
fn watch<P: Protocol>(
    events: impl IntoIterator<Item = (usize, ServiceEvent)>,
    mut directory: Directory<P>,
    sender: &Events<Found<P::Device>>,
) {
    for (service, event) in events {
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
                directory.resolved(service, resolved.fullname.clone(), record)
            }
            ServiceEvent::ServiceRemoved(_, fullname) => directory.removed(service, &fullname),
            _ => Vec::new(),
        };
        for found in found {
            log::debug!("{}: {found:?}", P::NAME);
            sender.tell(found);
        }
    }
}

#[cfg(test)]
#[path = "tests/mdns_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/mdns.rs"]
mod tests;
