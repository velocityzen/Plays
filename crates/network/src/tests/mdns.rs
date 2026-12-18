use super::*;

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
    for n in 0..MOST_KEPT {
        let name = n.to_string();
        directory.resolved(FIRST, format!("{name}.1"), record_at(n, &name, &name));
    }
    assert_eq!(directory.devices().len(), MOST_KEPT);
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
    assert_eq!(directory.devices().len(), MOST_KEPT);
    assert_eq!(
        directory.resolved(
            FIRST,
            "later.1".into(),
            record_at(MOST_KEPT, "later", "Later")
        ),
        [Found::Removed("2".into()), Found::Added("Later".into())]
    );
    // Another type has room of its own.
    assert_eq!(
        directory.resolved(SECOND, "new.2".into(), record("other", "Other")),
        [Found::Added("Other".into())]
    );
    assert_eq!(directory.records[FIRST].len(), MOST_KEPT);
}

#[test]
fn records_at_one_address_past_the_most_there_are_left_out() {
    let mut directory = Directory::<Named>::default();
    for n in 0..MOST_AT_ONE {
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
    assert_eq!(directory.devices().len(), MOST_AT_ONE);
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

/// What's found and isn't read waits a few at most, the rest let go.
#[test]
fn news_of_what_was_found_waits_to_be_read_a_few_at_most() {
    let directory = Mutex::new(Directory::<Named>::default());
    for n in 0..100 {
        let name = n.to_string();
        lock(&directory).resolved(FIRST, format!("{name}.1"), record_at(n, &name, &name));
    }
    let gone = (0..100).map(|n| ServiceEvent::ServiceRemoved(String::new(), format!("{n}.1")));
    let (sender, mut found) = events();
    watch(gone, FIRST, &directory, &sender);
    assert!(lock(&directory).devices().is_empty());
    let mut waiting = Vec::new();
    while let Ok(news) = found.try_recv() {
        waiting.push(news);
    }
    assert_eq!(waiting.len(), crate::events::MOST_WAITING);
    assert_eq!(waiting[0], Found::Removed("0".into()));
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
    let (browser, mut found) = Browser::<Named>::start_on(TESTS_PORT).expect("browsing");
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
    assert!(browser.devices().contains(&instance));

    drop(announced);
    let removed = Found::Removed(instance.clone());
    assert_eq!(
        crate::events::wait_for(&mut found, |news| *news == removed),
        Some(removed)
    );
    assert!(!browser.devices().contains(&instance));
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
