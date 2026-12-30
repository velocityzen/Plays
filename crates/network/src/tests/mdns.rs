use super::Advertised as _;
use super::*;
use crate::events::MAX_WAITING;
use crate::room::{MAX_KEPT, MAX_PER_ADDRESS};
use mdns_sd::UnregisterStatus;

/// A name is a device of its own.
impl Identified for String {
    fn id(&self) -> &str {
        self
    }
}

/// Devices that are a name, made from one record of the first type, or
/// one of the second if there's none of the first.
pub(super) struct Named;

impl Protocol for Named {
    type Device = String;
    const NAME: &'static str = "named";
    const SERVICES: &'static [&'static str] = &["_first._tcp.local.", "_second._tcp.local."];

    fn id(_: usize, record: &Record) -> Option<String> {
        record.txt("id").map(str::to_owned)
    }

    fn device(records: &[Option<&Record>]) -> Option<String> {
        let record = records.iter().flatten().next()?;
        Some(record.instance.clone())
    }

    fn claiming(device: String, id: &str) -> String {
        format!("{device} as {id}")
    }
}

const FIRST: usize = 0;
const SECOND: usize = 1;

pub(super) fn record(id: &str, name: &str) -> Record {
    Record {
        instance: name.into(),
        addresses: vec!["fe80::1".parse().unwrap(), "192.168.1.20".parse().unwrap()],
        port: 7000,
        txt: [("id".to_owned(), id.to_owned())].into(),
    }
}

#[test]
fn addresses_go_ipv4_first_once_each() {
    let mut record = record("a", "A");
    record.addresses.push("192.168.1.10".parse().unwrap());
    record.addresses.push("192.168.1.20".parse().unwrap());
    let addresses: Vec<SocketAddr> = ["192.168.1.10:7000", "192.168.1.20:7000", "[fe80::1]:7000"]
        .iter()
        .map(|address| address.parse().unwrap())
        .collect();
    assert_eq!(record.socket_addresses(), addresses);
    assert_eq!(record.txt("id"), Some("a"));
    assert_eq!(record.txt("nothing"), None);
}

#[test]
fn a_record_at_loopback_is_left_out() {
    let mut directory = Directory::<Named>::default();
    let mut at_loopback = record("a", "A");
    at_loopback.addresses = vec!["127.0.0.1".parse().unwrap(), "::1".parse().unwrap()];
    assert_eq!(directory.resolved(FIRST, "a.1".into(), at_loopback), []);
    assert!(directory.devices().is_empty());

    // Found, then at loopback too: only its other addresses kept.
    let mut also = record("a", "A");
    also.addresses.push("127.0.0.1".parse().unwrap());
    directory.resolved(FIRST, "a.1".into(), also);
    let kept = &directory.records[FIRST]["a.1"].record;
    assert_eq!(kept.addresses, record("a", "A").addresses);

    // Then at loopback alone, or nowhere: gone.
    let mut only = record("a", "A");
    only.addresses = vec!["0.0.0.0".parse().unwrap()];
    assert_eq!(
        directory.resolved(FIRST, "a.1".into(), only),
        [Found::Removed("A".into())]
    );
}

/// `record`, at an address of its own for `n`.
fn record_at(n: usize, id: &str, name: &str) -> Record {
    let address = IpAddr::from([10, 0, (n / 256) as u8, (n % 256) as u8]);
    Record {
        addresses: vec![address],
        ..record(id, name)
    }
}

#[test]
fn past_the_most_kept_the_record_resolved_longest_ago_makes_room() {
    let mut directory = Directory::<Named>::default();
    for n in 0..MAX_KEPT {
        let name = n.to_string();
        directory.resolved(FIRST, format!("{name}.1"), record_at(n, &name, &name));
    }
    assert_eq!(directory.devices().len(), MAX_KEPT);
    // As ones kept are resolved again, as ones sent without end are, a
    // device that comes later takes the place of the one resolved
    // longest ago.
    assert_eq!(
        directory.resolved(FIRST, "0.1".into(), record_at(0, "0", "Renamed")),
        [Found::Changed("Renamed".into())]
    );
    assert_eq!(
        directory.resolved(FIRST, "new.1".into(), record("new", "New")),
        [Found::Removed("1".into()), Found::Added("New".into())]
    );
    assert_eq!(directory.devices().len(), MAX_KEPT);
    assert_eq!(
        directory.resolved(
            FIRST,
            "later.1".into(),
            record_at(MAX_KEPT, "later", "Later")
        ),
        [Found::Removed("2".into()), Found::Added("Later".into())]
    );
    // Another type has room of its own.
    assert_eq!(
        directory.resolved(SECOND, "new.2".into(), record("other", "Other")),
        [Found::Added("Other".into())]
    );
    assert_eq!(directory.records[FIRST].len(), MAX_KEPT);
}

#[test]
fn records_at_one_address_past_the_most_there_are_left_out() {
    let mut directory = Directory::<Named>::default();
    for n in 0..MAX_PER_ADDRESS {
        let name = n.to_string();
        let found = directory.resolved(FIRST, format!("{name}.1"), record(&name, &name));
        assert_eq!(found, [Found::Added(name)]);
    }
    // One more there isn't kept, at another of its addresses either, nor
    // with others.
    let mut more = record("more", "More");
    assert_eq!(directory.resolved(FIRST, "more.1".into(), more.clone()), []);
    more.addresses.remove(0);
    assert_eq!(directory.resolved(FIRST, "more.1".into(), more.clone()), []);
    more.addresses.push("192.168.1.21".parse().unwrap());
    assert_eq!(directory.resolved(FIRST, "more.1".into(), more), []);
    assert_eq!(directory.devices().len(), MAX_PER_ADDRESS);
    // One kept there is resolved again as ever; one elsewhere, another
    // type, and one there once another's gone are kept.
    assert_eq!(
        directory.resolved(FIRST, "0.1".into(), record("0", "Renamed")),
        [Found::Changed("Renamed".into())]
    );
    assert_eq!(
        directory.resolved(FIRST, "other.1".into(), record_at(1, "other", "Other")),
        [Found::Added("Other".into())]
    );
    assert_eq!(
        directory.resolved(SECOND, "more.2".into(), record("more", "More")),
        [Found::Added("More".into())]
    );
    directory.removed(FIRST, "1.1");
    assert_eq!(
        directory.resolved(FIRST, "again.1".into(), record("again", "Again")),
        [Found::Added("Again".into())]
    );
}

#[test]
fn the_newest_record_of_a_type_wins() {
    let mut directory = Directory::<Named>::default();
    assert_eq!(
        directory.resolved(FIRST, "a.1".into(), record("a", "Old")),
        [Found::Added("Old".into())]
    );
    assert_eq!(
        directory.resolved(FIRST, "a.2".into(), record("a", "New")),
        [Found::Changed("New".into())]
    );
    assert_eq!(
        directory.resolved(SECOND, "a.3".into(), record("a", "Second")),
        [],
        "the first type's still counts first"
    );
    assert_eq!(
        directory.removed(FIRST, "a.2"),
        [Found::Changed("Old".into())]
    );
    assert_eq!(
        directory.removed(FIRST, "a.1"),
        [Found::Changed("Second".into())]
    );
    assert_eq!(
        directory.removed(SECOND, "a.3"),
        [Found::Removed("Second".into())]
    );
    assert!(directory.devices().is_empty());
}

#[test]
fn a_record_that_names_another_device_leaves_the_one_before() {
    let mut directory = Directory::<Named>::default();
    directory.resolved(FIRST, "shared".into(), record("a", "A"));
    assert_eq!(
        directory.resolved(FIRST, "shared".into(), record("b", "B")),
        [Found::Removed("A".into()), Found::Added("B".into())]
    );
    assert_eq!(directory.devices(), ["B"], "a has no record left");
    assert_eq!(directory.removed(SECOND, "shared"), [], "of another type");
    assert_eq!(
        directory.resolved(
            FIRST,
            "unnamed".into(),
            Record {
                txt: HashMap::new(),
                ..record("", "Nobody")
            }
        ),
        [],
        "a record without an id is no device"
    );
}

/// `record` at `addresses` alone.
fn at(record: Record, addresses: &[&str]) -> Record {
    Record {
        addresses: addresses.iter().map(|ip| ip.parse().unwrap()).collect(),
        ..record
    }
}

#[test]
fn a_record_of_a_known_id_at_another_address_is_a_device_of_its_own() {
    let mut directory = Directory::<Named>::default();
    directory.resolved(FIRST, "a.1".into(), record("a", "A"));
    let impostor = at(record("a", "Impostor"), &["fe80::66", "192.168.1.66"]);
    assert_eq!(
        directory.resolved(FIRST, "a.2".into(), impostor.clone()),
        [Found::Added("Impostor as a at 192.168.1.66".into())],
        "kept as its IPv4 address says"
    );
    assert_eq!(
        directory.resolved(
            SECOND,
            "a.3".into(),
            at(record("a", "Also"), &["192.168.1.66"])
        ),
        [],
        "the first type's still counts first"
    );
    assert_eq!(
        directory.resolved(FIRST, "a.1".into(), record("a", "A")),
        [],
        "the first, heard again, is as it was"
    );
    assert_eq!(directory.devices(), ["A", "Impostor as a at 192.168.1.66"]);
    // The first gone, the one heard of next is the id's.
    assert_eq!(
        directory.removed(FIRST, "a.1"),
        [
            Found::Removed("Impostor as a at 192.168.1.66".into()),
            Found::Changed("Impostor".into())
        ]
    );
    assert_eq!(directory.devices(), ["Impostor"]);
}

#[test]
fn a_device_s_records_at_new_addresses_are_still_its_own() {
    let mut directory = Directory::<Named>::default();
    directory.resolved(FIRST, "a.1".into(), record("a", "A"));
    directory.resolved(FIRST, "b.1".into(), at(record("b", "B"), &["192.168.1.40"]));
    // Its address changed, and then the other type's record of it at
    // both.
    assert_eq!(
        directory.resolved(FIRST, "a.1".into(), at(record("a", "A"), &["192.168.1.30"])),
        []
    );
    let both = at(record("a", "Second"), &["192.168.1.30", "192.168.1.31"]);
    directory.resolved(SECOND, "a.2".into(), both);
    // Then another record of it, at an address of the other type's only.
    assert_eq!(
        directory.resolved(
            FIRST,
            "a.3".into(),
            at(record("a", "New"), &["192.168.1.31"])
        ),
        [Found::Changed("New".into())]
    );
    assert_eq!(directory.devices(), ["New", "B"]);
}

/// However many are found and gone while nothing reads of them, each is told
/// of, whichever type its record is of; one that came and went is not.
#[test]
fn each_device_found_or_gone_is_told_of_however_many_wait() {
    let many = MAX_WAITING * 2;
    let mut directory = Directory::<Named>::default();
    for n in 0..many {
        let name = format!("{n:03}");
        directory.resolved(n % 2, format!("{name}.1"), record_at(n, &name, &name));
    }
    let gone = |n: usize| ServiceEvent::ServiceRemoved(String::new(), format!("{n:03}.1"));
    let (sender, mut found) = events();
    watch((0..many).map(|n| (n % 2, gone(n))), directory, &sender);
    let told: Vec<_> = std::iter::from_fn(|| found.try_recv().ok()).collect();
    let all: Vec<_> = (0..many)
        .map(|n| Found::Removed(format!("{n:03}")))
        .collect();
    assert_eq!(told, all);
}

/// What's said of all types is taken as it comes, of one after another's
/// ended too, till all have.
#[test]
fn what_is_said_of_every_type_is_heard_till_all_end() {
    let ((first, said_first), (second, said_second)) = (flume::unbounded(), flume::unbounded());
    let mut said = Said::of(vec![said_first, said_second]);
    let name = |n: u8| ServiceEvent::ServiceRemoved(String::new(), n.to_string());
    let mut next = || match said.next() {
        Some((service, ServiceEvent::ServiceRemoved(_, name))) => Some((service, name)),
        Some((_, other)) => panic!("{other:?}"),
        None => None,
    };
    second.send(name(1)).unwrap();
    assert_eq!(next(), Some((SECOND, "1".into())));
    first.send(name(2)).unwrap();
    assert_eq!(next(), Some((FIRST, "2".into())));
    first.send(name(3)).unwrap();
    drop(first);
    assert_eq!(next(), Some((FIRST, "3".into())), "sent before it ended");
    second.send(name(4)).unwrap();
    assert_eq!(next(), Some((SECOND, "4".into())), "though the first ended");
    drop(second);
    assert_eq!(next(), None);
    assert_eq!(next(), None, "still");
    assert!(Said::of(Vec::new()).next().is_none(), "none browsed");
}

#[test]
fn a_txt_entry_of_255_bytes_is_taken_and_one_longer_refused() {
    let at_most = "v".repeat(255 - "key=".len());
    let taken = checked(&[("key", &at_most)]).unwrap();
    assert_eq!(taken, [("key".to_owned(), at_most.clone())], "whole");
    let longer = format!("{at_most}v");
    let Err(AdvertError::Txt(why)) = checked(&[("id", "1"), ("key", &longer)]) else {
        panic!("taken");
    };
    assert!(why.contains("256 bytes"), "{why}");
}

#[test]
fn a_txt_key_mdns_cant_carry_is_refused() {
    for key in ["", "a=b", "naïve", "tab\t", "\u{7f}"] {
        assert!(
            matches!(checked(&[(key, "1")]), Err(AdvertError::Txt(_))),
            "{key:?} taken"
        );
    }
    assert!(checked(&[("id", "1"), ("ID", "2")]).is_err(), "given twice");
    assert!(checked(&[("id", ""), ("pv", "1"), ("a b", "c")]).is_ok());
}

/// Records of one test service, each a device of its own by its name;
/// a test tells its own apart by their `id`, as others may run at once on
/// the network.
struct Advertised;

impl Identified for Record {
    fn id(&self) -> &str {
        &self.instance
    }
}

impl Protocol for Advertised {
    type Device = Record;
    const NAME: &'static str = "advertised";
    const SERVICES: &'static [&'static str] = &["_plays-test._tcp.local."];

    fn id(_: usize, record: &Record) -> Option<String> {
        Some(record.instance.clone())
    }

    fn device(records: &[Option<&Record>]) -> Option<Record> {
        records
            .iter()
            .flatten()
            .next()
            .map(|record| (*record).clone())
    }

    fn claiming(device: Record, _: &str) -> Record {
        device
    }
}

/// Whether this computer can send to mDNS's group on the network: a
/// computer without an address but its own can't, nor a test macOS keeps
/// off the local network. Skipped, it says so.
fn on_a_network() -> bool {
    let address = if_addrs::get_if_addrs()
        .unwrap()
        .into_iter()
        .find(|interface| !interface.is_loopback() && interface.ip().is_ipv4())
        .map(|interface| interface.ip());
    let Some(address) = address else {
        test_skipped::skip(
            test_skipped::Need::Network,
            "no address but this computer's own",
        );
        return false;
    };
    // An empty DNS message, which those answering mDNS pass over.
    let sent = std::net::UdpSocket::bind((address, 0))
        .and_then(|socket| socket.send_to(&[0; 12], "224.0.0.251:5353"));
    if let Err(err) = sent {
        test_skipped::skip(
            test_skipped::Need::Multicast,
            &format!("can't send to mDNS from {address}: {err}"),
        );
        return false;
    }
    true
}

/// A service of the tests', with `txt`.
fn advertised(instance: &str, txt: &[(&str, &str)]) -> Service {
    Service {
        kind: "_plays-test._tcp.local.".into(),
        instance: instance.into(),
        port: 7000,
        txt: txt
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
    }
}

/// A host of its own: another advert's going would withdraw its
/// addresses too.
fn host() -> String {
    format!("plays-test-{}.local.", rand_suffix())
}

/// An id no other test's advert has.
fn unique(name: &str) -> String {
    format!("{name}-{}-{}", std::process::id(), rand_suffix())
}

fn rand_suffix() -> u64 {
    use std::hash::{BuildHasher, RandomState};
    RandomState::new().hash_one(0u8)
}

/// What's found of `id` that `wanted` picks, those before it let go of.
fn found(
    events: &mut crate::events::Receiver<Found<Record>>,
    id: &str,
    mut wanted: impl FnMut(&Found<Record>) -> bool,
) -> Found<Record> {
    let ours = |found: &Found<Record>| {
        let (Found::Added(record) | Found::Changed(record) | Found::Removed(record)) = found;
        record.txt("id") == Some(id)
    };
    crate::events::wait_for(events, |found| ours(found) && wanted(found)).expect("browsing goes on")
}

/// An advert is found with its TXT record, at this computer's addresses
/// on the network and its port; a new TXT record is told of; and once
/// it's let go of, it's gone.
#[test]
fn an_advert_is_found_told_of_and_gone_once_let_go_of() {
    if !on_a_network() {
        return;
    }
    let (_browser, mut events) = Browser::<Advertised>::start().unwrap();
    let id = unique("advert");
    // Named apart from those of tests running elsewhere on the network,
    // which would be renamed otherwise.
    let name = format!("Living Room {id}");
    let mut advert =
        Advert::start(&host(), advertised(&name, &[("id", &id), ("dec", "h264")])).unwrap();

    let Found::Added(record) = found(&mut events, &id, |found| matches!(found, Found::Added(_)))
    else {
        unreachable!()
    };
    assert_eq!(record.instance, name);
    assert_eq!(record.port, 7000);
    assert_eq!(record.txt("dec"), Some("h264"));
    assert!(
        record
            .addresses
            .iter()
            .any(|address| !address.is_loopback())
    );

    advert
        .set_txt(&[("id", &id), ("dec", "h264,hevc")])
        .unwrap();
    let Found::Changed(record) = found(
        &mut events,
        &id,
        |found| matches!(found, Found::Changed(record) if record.txt("dec") == Some("h264,hevc")),
    ) else {
        unreachable!()
    };
    assert_eq!(record.instance, name);

    drop(advert);
    found(&mut events, &id, |found| matches!(found, Found::Removed(_)));
}

/// Renamed, an advert is found by its new name, and not by the one
/// before.
#[test]
fn an_advert_renamed_is_found_by_its_new_name() {
    if !on_a_network() {
        return;
    }
    let (_browser, mut events) = Browser::<Advertised>::start().unwrap();
    let id = unique("renamed");
    let mut advert =
        Advert::start(&host(), advertised(&format!("Study {id}"), &[("id", &id)])).unwrap();
    found(&mut events, &id, |found| matches!(found, Found::Added(_)));
    let (study, kitchen) = (format!("Study {id}"), format!("Kitchen {id}"));
    advert.rename(&kitchen).unwrap();
    assert_eq!(advert.service.instance, kitchen);
    // The new name is found, and the one before is gone, in either order.
    let (mut added, mut removed) = (false, false);
    found(&mut events, &id, |found| {
        match found {
            Found::Added(record) => added |= record.instance == kitchen,
            Found::Removed(record) => removed |= record.instance == study,
            Found::Changed(_) => {}
        }
        added && removed
    });
}

/// Renamed, an advert has its addresses at another host: the name before,
/// gone, takes its host's with it. A new TXT record leaves the host.
#[test]
fn an_advert_renamed_has_its_addresses_at_another_host() {
    if !on_a_network() {
        return;
    }
    // Straight from mDNS, as a record has no host.
    let daemon = ServiceDaemon::new().unwrap();
    let id = unique("hosts");
    let (study, kitchen) = (format!("Study {id}"), format!("Kitchen {id}"));
    let events = daemon.browse(&advertised(&study, &[]).kind).unwrap();
    let found_at = |instance: &str, dec: &str| {
        events
            .iter()
            .find_map(|event| match event {
                ServiceEvent::ServiceResolved(service)
                    if instance_name_unescaped(&service.fullname) == instance
                        && service.txt_properties.get_property_val_str("dec") == Some(dec) =>
                {
                    Some(service.host.clone())
                }
                _ => None,
            })
            .expect("browsing goes on")
    };

    let mut advert = Advert::start(&host(), advertised(&study, &[("dec", "h264")])).unwrap();
    let before = found_at(&study, "h264");
    advert.rename(&kitchen).unwrap();
    let renamed = found_at(&kitchen, "h264");
    assert_ne!(renamed, before);
    advert.set_txt(&[("dec", "hevc")]).unwrap();
    assert_eq!(found_at(&kitchen, "hevc"), renamed);
    let _ = daemon.shutdown();
}

/// Renamed, whether to another name or to the same in another case, an
/// advert has the new name and only that.
#[test]
fn an_advert_renamed_is_advertised_as_that_alone() {
    let id = unique("alone");
    let study = format!("Study {id}");
    for name in [format!("STUDY {id}"), format!("Kitchen {id}")] {
        let mut advert = Advert::start(&host(), advertised(&study, &[("id", &id)])).unwrap();
        advert.rename(&name).unwrap();
        assert_eq!(advert.service.instance, name);
        // What's advertised can be withdrawn, once.
        let withdrawn = |fullname: &str| {
            let said = advert.daemon.unregister(fullname).unwrap().recv();
            matches!(said, Ok(UnregisterStatus::OK))
        };
        assert!(withdrawn(&advert.fullname), "{name} is advertised");
        let before = service_info(&host(), &advertised(&study, &[]), Probe::First).unwrap();
        assert!(!withdrawn(before.get_fullname()), "{study} is not");
    }
}

/// Each name has a host of its own, which it has again once gone back to,
/// in whatever case.
#[test]
fn a_name_has_a_host_of_its_own_and_always_the_same() {
    let study = host_of("plays-3f2a.local.", "Study");
    assert!(study.starts_with("plays-3f2a-"), "{study}");
    assert!(study.ends_with(".local."), "{study}");
    assert_eq!(study.matches('.').count(), 2, "{study}");
    assert_ne!(study, host_of("plays-3f2a.local.", "Kitchen"));
    assert_ne!(study, host_of("plays-77aa.local.", "Study"));
    assert_eq!(study, host_of("plays-3f2a.local.", "Study"));
    assert_eq!(study, host_of("plays-3f2a.local.", "STUDY"));
}

/// A TXT record it can't carry is refused, and the one before stays; the
/// same one again isn't sent.
#[test]
fn a_txt_record_refused_leaves_the_one_before() {
    let mut advert =
        Advert::start(&host(), advertised(&unique("refused"), &[("id", "1")])).unwrap();
    let long = "v".repeat(300);
    assert!(matches!(
        advert.set_txt(&[("id", &long)]),
        Err(AdvertError::Txt(_))
    ));
    assert_eq!(advert.service.txt, [("id".to_owned(), "1".to_owned())]);
    assert!(matches!(
        Advert::start(&host(), advertised(&unique("hall"), &[("id", &long)])),
        Err(AdvertError::Txt(_))
    ));
}

/// A name not held yet is asked for on the network first; one held, with
/// another TXT record, isn't, or it would hear its own records from
/// before and take them for another's.
#[test]
fn only_a_name_not_held_yet_is_asked_for_first() {
    let service = advertised("Den", &[("id", "1")]);
    assert!(
        service_info(&host(), &service, Probe::First)
            .unwrap()
            .requires_probe()
    );
    assert!(
        !service_info(&host(), &service, Probe::Held)
            .unwrap()
            .requires_probe()
    );
}

/// The tests' own port for mDNS, which no device on the network hears.
const TESTS_PORT: u16 = 5454;

fn service(instance: &str, txt: &[(&str, &str)]) -> Service {
    Service {
        kind: Named::SERVICES[FIRST].into(),
        instance: instance.into(),
        port: 7000,
        txt: txt
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
    }
}

#[test]
fn an_announced_service_is_found_and_gone_once_dropped() {
    // Another run of the tests at once announces its own.
    let instance = format!("Announced {}", std::process::id());
    let (_browser, mut found) = Browser::<Named>::start_on(TESTS_PORT).expect("browsing");
    let announced = Announced::start_on(
        TESTS_PORT,
        "announced-test.local.",
        &[service(&instance, &[("id", &instance)])],
    )
    .expect("announced");
    let added = Found::Added(instance.clone());
    assert_eq!(
        crate::events::wait_for(&mut found, |news| *news == added),
        Some(added)
    );

    drop(announced);
    let removed = Found::Removed(instance.clone());
    assert_eq!(
        crate::events::wait_for(&mut found, |news| *news == removed),
        Some(removed)
    );
}

/// The addresses `daemon` goes on, on every interface it uses.
fn addresses(daemon: &ServiceDaemon) -> Vec<IpAddr> {
    let status = daemon.status().expect("asked").recv().expect("answered");
    let mdns_sd::DaemonStatus::Running(running) = status else {
        panic!("running")
    };
    let joined = running.enabled_intfs().iter();
    joined
        .flat_map(|interface| interface.ipv4().into_iter().chain(interface.ipv6()))
        .flat_map(|membership| membership.addrs().iter().copied())
        .collect()
}

/// On a test's port, the browser and what's announced go on this
/// computer's loopback alone, which no device on the network hears.
#[test]
fn on_a_tests_port_mdns_goes_on_loopback_alone() {
    let (browser, _found) = Browser::<Named>::start_on(TESTS_PORT).expect("browsing");
    let service = service("Loopback", &[("id", "loopback")]);
    let announced =
        Announced::start_on(TESTS_PORT, "loopback-test.local.", &[service]).expect("announced");
    for daemon in [&browser.daemon, &announced.daemon] {
        let at = addresses(daemon);
        assert!(!at.is_empty(), "on loopback");
        assert!(at.iter().all(IpAddr::is_loopback), "{at:?}");
    }
}

#[test]
fn a_service_with_a_txt_record_mdns_cannot_carry_is_not_announced() {
    let long = "x".repeat(300);
    for txt in [[("a=b", "c")], [("long", long.as_str())]] {
        let announced = Announced::start_on(
            TESTS_PORT,
            "refused-test.local.",
            &[service("Fine", &[("id", "fine")]), service("Refused", &txt)],
        );
        assert!(announced.is_err(), "{txt:?}");
    }
}
