use network::room::MAX_PER_ADDRESS;

use super::*;
use crate::device::Service;
use crate::fake::{FakeRenderer, Kind as Renderer};
use crate::ssdp::LONGEST_AGE;

impl Directory {
    /// The renderers it knows of, sorted by name.
    pub(super) fn devices(&self) -> Vec<Device> {
        let mut devices: Vec<Device> = self
            .entries
            .iter()
            .filter_map(|(key, entry)| entry.device_as(key))
            .collect();
        devices.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        devices
    }
}

pub(super) fn advert(udn: &str, kind: &str) -> Advert {
    Advert {
        udn: udn.into(),
        kind: kind.into(),
        location: format!("http://192.0.2.10/{udn}.xml"),
        max_age: Duration::from_secs(60),
    }
}

/// `advert` for a renderer at an address of its own, the `n`th.
fn renderer_at(n: usize) -> Advert {
    Advert {
        location: format!("http://10.0.{}.{}/dmr", n / 256, n % 256),
        ..advert(&format!("uuid:tv-{n}"), MEDIA_RENDERER)
    }
}

/// Where `advert`'s description is to be read from, if it is.
fn asks(directory: &mut Directory, advert: &Advert, now: Instant) -> Option<String> {
    directory.alive(advert, now).map(|(_, location)| location)
}

pub(super) fn device(name: &str) -> Device {
    Device {
        id: format!("uuid:{name}"),
        name: name.into(),
        manufacturer: String::new(),
        model: String::new(),
        location: String::new(),
        icons: Vec::new(),
        av_transport: Service {
            kind: "urn:schemas-upnp-org:service:AVTransport:1".into(),
            control: "http://192.0.2.10/control".into(),
            events: None,
        },
        rendering_control: None,
        connection_manager: None,
    }
}

#[test]
fn past_the_most_kept_the_renderer_heard_from_longest_ago_makes_room() {
    let mut directory = Directory::default();
    let now = Instant::now();
    let tvs: Vec<_> = (0..=MAX_KEPT + 1).map(renderer_at).collect();
    for (n, tv) in tvs[..MAX_KEPT].iter().enumerate() {
        let heard = now + Duration::from_millis(n as u64);
        assert!(asks(&mut directory, tv, heard).is_some());
    }
    directory.described("uuid:tv-1", &tvs[1].location, Ok(device("tv-1")));
    // As those kept are heard from again, as adverts sent without end
    // are, one switched on later takes the place of the one heard from
    // longest ago.
    let later = |seconds| now + Duration::from_secs(seconds);
    asks(&mut directory, &tvs[0], later(1));
    let one_more = &tvs[MAX_KEPT];
    assert!(asks(&mut directory, one_more, later(2)).is_some());
    assert_eq!(directory.entries.len(), MAX_KEPT);
    assert!(directory.entries.contains_key("uuid:tv-0"));
    assert!(!directory.entries.contains_key("uuid:tv-1"));
    assert_eq!(
        std::mem::take(&mut directory.made_room),
        [Found::Removed(device("tv-1"))]
    );
    assert!(asks(&mut directory, &tvs[MAX_KEPT + 1], later(3)).is_some());
    assert!(!directory.entries.contains_key("uuid:tv-2"));
}

#[test]
fn renderers_at_one_address_past_the_most_there_are_let_be() {
    let mut directory = Directory::default();
    let now = Instant::now();
    // As many as may be described there in the minutes it takes.
    let minute = |n: usize| now + MINUTE * u32::try_from(n / DESCRIBED_A_MINUTE).unwrap();
    let at = |n: usize| Advert {
        location: format!("http://192.0.2.20/{n}.xml"),
        ..advert(&format!("uuid:tv-{n}"), MEDIA_RENDERER)
    };
    for n in 0..MAX_PER_ADDRESS {
        assert!(asks(&mut directory, &at(n), minute(n)).is_some(), "{n}");
    }
    let then = minute(MAX_PER_ADDRESS + DESCRIBED_A_MINUTE);
    let one_more = at(MAX_PER_ADDRESS);
    assert_eq!(asks(&mut directory, &one_more, then), None, "one too many");
    assert!(
        asks(&mut directory, &renderer_at(1), then).is_some(),
        "elsewhere"
    );
    directory.byebye("uuid:tv-0");
    assert!(
        asks(&mut directory, &one_more, then).is_some(),
        "once one there goes"
    );
}

#[test]
fn a_description_too_many_wait_for_is_asked_for_when_next_heard() {
    let mut directory = Directory::default();
    let now = Instant::now();
    let (asks, asked) = mpsc::channel();
    let mut describers = Describers::with(vec![asks]);
    let tv = advert("uuid:tv", MEDIA_RENDERER);
    let speaker = advert("uuid:speaker", MEDIA_RENDERER);
    ask_for(&mut directory, &mut describers, &tv, now);
    assert_eq!(
        asked.try_recv(),
        Ok(("uuid:tv".to_owned(), tv.location.clone()))
    );
    let busy = || ("busy".to_owned(), String::new());
    for _ in 0..WAITING {
        assert!(describers.ask(busy()));
    }
    ask_for(&mut directory, &mut describers, &speaker, now);
    assert!(
        !directory.entries.contains_key("uuid:speaker"),
        "no room for the speaker's"
    );
    describers.done(0);
    ask_for(&mut directory, &mut describers, &speaker, now);
    for _ in 0..WAITING {
        assert_eq!(asked.try_recv(), Ok(busy()));
        describers.done(0);
    }
    assert_eq!(
        asked.try_recv(),
        Ok(("uuid:speaker".to_owned(), speaker.location.clone())),
        "asked for again once heard again"
    );

    // One described already, moving while there's no room, is asked
    // for again too, and kept meanwhile.
    directory.described("uuid:tv", &tv.location, Ok(device("TV")));
    let moved = Advert {
        location: "http://192.0.2.10/moved.xml".into(),
        ..tv.clone()
    };
    for _ in 0..WAITING {
        assert!(describers.ask(busy()));
    }
    ask_for(&mut directory, &mut describers, &moved, now);
    assert_eq!(directory.devices(), [device("TV")]);
    for _ in 0..WAITING {
        describers.done(0);
        assert_eq!(asked.try_recv(), Ok(busy()));
    }
    ask_for(&mut directory, &mut describers, &moved, now);
    describers.done(0);
    assert_eq!(
        asked.try_recv(),
        Ok(("uuid:tv".to_owned(), moved.location.clone()))
    );
}

/// Each thread reads one description at a time, and what waits goes to the
/// first one free, the first asked for first: a renderer slow to answer
/// holds up its thread alone.
#[test]
fn a_slow_description_holds_up_no_other() {
    let (threads, reading): (Vec<_>, Vec<_>) = (0..2).map(|_| mpsc::channel()).unzip();
    let mut describers = Describers::with(threads);
    let renderer = |name: &str| (name.to_owned(), format!("http://192.0.2.10/{name}.xml"));
    let given = |by: usize| reading[by].try_recv().ok().map(|(key, _)| key);
    for name in ["slow", "second", "third", "fourth"] {
        assert!(describers.ask(renderer(name)), "{name}");
    }
    assert_eq!(given(0).as_deref(), Some("slow"));
    assert_eq!(given(1).as_deref(), Some("second"));
    assert_eq!((given(0), given(1)), (None, None), "one each at a time");
    describers.done(1);
    assert_eq!(given(1).as_deref(), Some("third"));
    describers.done(1);
    assert_eq!(given(1).as_deref(), Some("fourth"));
    // Free, it's given the next at once.
    describers.done(1);
    assert_eq!(given(1), None);
    assert!(describers.ask(renderer("fifth")));
    assert_eq!(given(1).as_deref(), Some("fifth"));
    assert_eq!(given(0), None, "still at the first");
}

/// A description isn't waited for from a thread that's gone.
#[test]
fn a_description_no_thread_can_read_is_asked_for_when_next_heard() {
    let mut directory = Directory::default();
    let (asks, asked) = mpsc::channel();
    drop(asked);
    let mut describers = Describers::with(vec![asks]);
    let tv = advert("uuid:tv", MEDIA_RENDERER);
    ask_for(&mut directory, &mut describers, &tv, Instant::now());
    assert!(directory.entries.is_empty());
}

#[test]
fn renderers_are_described_once_and_last_their_max_age() {
    let mut directory = Directory::default();
    let now = Instant::now();
    let service = advert("uuid:tv", "urn:schemas-upnp-org:service:AVTransport:1");
    assert_eq!(
        asks(&mut directory, &service, now),
        None,
        "not about a renderer"
    );
    let tv = advert("uuid:tv", MEDIA_RENDERER);
    assert_eq!(
        asks(&mut directory, &tv, now),
        Some("http://192.0.2.10/uuid:tv.xml".into())
    );
    assert_eq!(asks(&mut directory, &tv, now), None, "being described");
    assert_eq!(
        directory.described("uuid:tv", &tv.location, Ok(device("TV"))),
        Some(Found::Added(device("TV")))
    );
    assert_eq!(
        directory.described("uuid:tv", &tv.location, Ok(device("TV"))),
        None
    );
    assert_eq!(directory.devices(), [device("TV")]);

    // Any advert of its renews it.
    assert_eq!(
        asks(&mut directory, &service, now + Duration::from_secs(50)),
        None
    );
    assert!(directory.expire(now + Duration::from_secs(100)).is_empty());
    assert_eq!(
        directory.expire(now + Duration::from_secs(110)),
        [Found::Removed(device("TV"))]
    );
    assert!(directory.devices().is_empty());
}

#[test]
fn a_renderer_whose_description_moves_is_described_again() {
    let mut directory = Directory::default();
    let now = Instant::now();
    let tv = advert("uuid:tv", MEDIA_RENDERER);
    asks(&mut directory, &tv, now);
    directory.described("uuid:tv", &tv.location, Ok(device("TV")));
    let moved = Advert {
        location: "http://192.0.2.10:8080/dmr".into(),
        ..tv.clone()
    };
    assert_eq!(
        asks(&mut directory, &moved, now),
        Some(moved.location.clone())
    );
    assert_eq!(
        directory.described("uuid:tv", &tv.location, Ok(device("Old"))),
        None,
        "the old description is stale"
    );
    assert_eq!(
        directory.described("uuid:tv", &moved.location, Ok(device("Renamed"))),
        Some(Found::Changed(device("Renamed")))
    );
    assert_eq!(
        directory.described(
            "uuid:tv",
            &moved.location,
            Err(crate::Error::protocol("no"))
        ),
        None,
        "a failed read keeps what was read"
    );
    assert_eq!(
        directory.byebye("uuid:tv"),
        [Found::Removed(device("Renamed"))]
    );
    assert_eq!(directory.byebye("uuid:tv"), []);
}

/// A renderer whose description moves and can't be read there at first,
/// as when it says where it is before it answers there, is kept as it was
/// and read when next heard from.
#[test]
fn a_renderer_whose_description_moves_is_read_again_when_its_first_read_fails() {
    let mut directory = Directory::default();
    let now = Instant::now();
    let tv = advert("uuid:tv", MEDIA_RENDERER);
    asks(&mut directory, &tv, now);
    directory.described("uuid:tv", &tv.location, Ok(device("TV")));
    let moved = Advert {
        location: "http://192.0.2.10:8080/dmr".into(),
        ..tv.clone()
    };
    assert_eq!(
        asks(&mut directory, &moved, now),
        Some(moved.location.clone())
    );
    let failed = Err(crate::Error::protocol("not yet"));
    assert_eq!(
        directory.described("uuid:tv", &moved.location, failed),
        None
    );
    assert_eq!(directory.devices(), [device("TV")], "kept meanwhile");
    assert_eq!(
        asks(&mut directory, &moved, now),
        Some(moved.location.clone()),
        "read again"
    );
    assert_eq!(
        directory.described("uuid:tv", &moved.location, Ok(device("Moved"))),
        Some(Found::Changed(device("Moved")))
    );
    assert_eq!(asks(&mut directory, &moved, now), None, "and not again");
}

/// Another host giving a renderer's UDN, as anyone can, is a renderer of
/// its own while the first is where it was, its id told apart; once the
/// first lapses or says byebye, it's kept by the UDN.
#[test]
fn another_host_giving_a_renderer_s_udn_is_a_renderer_of_its_own() {
    let mut directory = Directory::default();
    let now = Instant::now();
    let later = |seconds| now + Duration::from_secs(seconds);
    let tv = advert("uuid:tv", MEDIA_RENDERER);
    directory.alive(&tv, now);
    directory.described("uuid:tv", &tv.location, Ok(device("TV")));
    let other = Advert {
        location: "http://192.0.2.66/dmr".into(),
        max_age: Duration::from_secs(120),
        ..tv.clone()
    };
    let key = "uuid:tv at 192.0.2.66";
    assert_eq!(
        directory.alive(&other, later(10)),
        Some((key.to_owned(), other.location.clone()))
    );
    let mut claiming = device("TV");
    claiming.id = key.into();
    assert_eq!(
        directory.described(key, &other.location, Ok(device("TV"))),
        Some(Found::Added(claiming.clone()))
    );
    assert_eq!(directory.devices(), [device("TV"), claiming.clone()]);
    assert_eq!(
        directory.alive(&tv, later(20)),
        None,
        "the first's as it was"
    );
    assert_eq!(directory.alive(&other, later(20)), None);
    // Its byebye takes only itself, and the first's only the first.
    let other_ip = "192.0.2.66".parse().unwrap();
    let tv_ip = "192.0.2.10".parse().unwrap();
    assert_eq!(
        directory.byebye_from("uuid:tv", other_ip),
        [Found::Removed(claiming.clone())]
    );
    assert_eq!(directory.devices(), [device("TV")]);
    directory.alive(&other, later(30));
    directory.described(key, &other.location, Ok(device("TV")));
    assert_eq!(
        directory.byebye_from("uuid:tv", tv_ip),
        [
            Found::Removed(device("TV")),
            Found::Removed(claiming),
            Found::Added(device("TV"))
        ],
        "the other kept by the UDN now, with its own id"
    );
    assert_eq!(directory.devices(), [device("TV")]);
    assert_eq!(directory.byebye_from("uuid:tv", tv_ip), []);

    // The first lapsing with one claiming its UDN: the one that's left is
    // kept by it, and lapses when its own adverts do.
    let mut directory = Directory::default();
    directory.alive(&tv, now);
    directory.described("uuid:tv", &tv.location, Ok(device("TV")));
    directory.alive(&other, later(10));
    directory.described(key, &other.location, Ok(device("Other")));
    let found = directory.expire(later(60));
    assert_eq!(found.len(), 3, "{found:?}");
    assert_eq!(directory.devices(), [device("Other")]);
    assert_eq!(directory.alive(&other, later(70)), None, "where it was");
    assert_eq!(
        directory.alive(&tv, later(70)),
        Some(("uuid:tv at 192.0.2.10".to_owned(), tv.location.clone())),
        "and the first back is the one of its own now"
    );
    assert_eq!(
        directory.expire(later(200)),
        [Found::Removed(device("Other"))]
    );
}

/// Of several claiming a renderer's UDN, the first heard of is kept by it
/// once the renderer's gone; and they lapsing with it, none is.
#[test]
fn the_first_heard_of_claiming_a_gone_renderer_s_udn_is_kept_by_it() {
    let now = Instant::now();
    let later = |seconds| now + Duration::from_secs(seconds);
    let tv = advert("uuid:tv", MEDIA_RENDERER);
    let at = |n: usize| Advert {
        location: format!("http://192.0.2.{}/dmr", 100 + n),
        ..tv.clone()
    };
    let claims = |directory: &mut Directory| {
        directory.alive(&tv, now);
        directory.described("uuid:tv", &tv.location, Ok(device("TV")));
        for n in 0..8 {
            let (key, location) = directory.alive(&at(n), later(n as u64 + 1)).unwrap();
            directory.described(&key, &location, Ok(device(&format!("Claim{n}"))));
        }
    };
    let mut directory = Directory::default();
    claims(&mut directory);
    directory.byebye_from("uuid:tv", "192.0.2.10".parse().unwrap());
    let kept = directory.devices();
    let first = kept.iter().find(|device| device.name == "Claim0").unwrap();
    assert_eq!(first.id, "uuid:Claim0", "kept by the UDN, with its own id");
    assert_eq!(
        directory.alive(&at(0), later(10)),
        None,
        "and heard again, it's where it was"
    );

    let mut directory = Directory::default();
    claims(&mut directory);
    directory.expire(later(100));
    assert!(directory.devices().is_empty(), "{:?}", directory.devices());
}

/// A renderer's description lapsing, though other adverts of it keep it,
/// it's taken as moved when heard of at another address.
#[test]
fn a_renderer_whose_description_has_lapsed_moves_to_another_address() {
    let mut directory = Directory::default();
    let now = Instant::now();
    let tv = advert("uuid:tv", MEDIA_RENDERER);
    directory.alive(&tv, now);
    directory.described("uuid:tv", &tv.location, Ok(device("TV")));
    let root = Advert {
        max_age: Duration::from_secs(600),
        ..advert("uuid:tv", "upnp:rootdevice")
    };
    directory.alive(&root, now);
    let moved = Advert {
        location: "http://192.0.2.11/dmr".into(),
        ..tv.clone()
    };
    let later = now + Duration::from_secs(61);
    assert_eq!(
        directory.alive(&moved, later),
        Some(("uuid:tv".to_owned(), moved.location.clone()))
    );
}

#[test]
fn a_description_is_fetched_only_from_where_its_advert_came_from() {
    let notify = b"NOTIFY * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\n\
            CACHE-CONTROL: max-age=1800\r\n\
            LOCATION: http://192.0.2.10:9197/dmr\r\nNT: urn:schemas-upnp-org:device:MediaRenderer:1\r\n\
            NTS: ssdp:alive\r\nUSN: uuid:tv::urn:schemas-upnp-org:device:MediaRenderer:1\r\n\r\n";
    let advert = Message::parse(notify).expect("an advert");
    let tv = SocketAddr::from(([192, 0, 2, 10], 1900));
    assert_eq!(from_its_device(advert.clone(), tv), Some(advert.clone()));
    assert_eq!(
        from_its_device(advert, SocketAddr::from(([192, 0, 2, 66], 1900))),
        None
    );
    let byebye = b"NOTIFY * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\n\
            NT: urn:schemas-upnp-org:device:MediaRenderer:1\r\nNTS: ssdp:byebye\r\n\
            USN: uuid:tv::urn:schemas-upnp-org:device:MediaRenderer:1\r\n\r\n";
    let byebye = Message::parse(byebye).expect("a goodbye");
    assert_eq!(
        from_its_device(byebye.clone(), SocketAddr::from(([127, 0, 0, 1], 1900))),
        Some(byebye)
    );
}

/// A renderer at a link-local address, which it gives without a zone or
/// with its own, is reached through the interface it was heard on.
#[test]
fn a_link_local_renderer_is_reached_in_the_zone_it_was_heard_in() {
    let heard = |location: &str, from: &str| {
        let notify = format!(
            "NOTIFY * HTTP/1.1\r\nHOST: [ff02::c]:1900\r\nLOCATION: {location}\r\n\
             NT: {MEDIA_RENDERER}\r\nNTS: ssdp:alive\r\nUSN: uuid:tv::{MEDIA_RENDERER}\r\n\r\n"
        );
        let message = Message::parse(notify.as_bytes()).expect("an advert");
        match from_its_device(message, from.parse().unwrap()) {
            Some(Message::Alive(advert)) => Some(advert.location),
            _ => None,
        }
    };
    let from = "[fe80::1c:2%7]:1900";
    let reached = Some("http://[fe80::1c:2%7]:9197/dmr".to_owned());
    assert_eq!(heard("http://[fe80::1c:2]:9197/dmr", from), reached);
    assert_eq!(heard("http://[fe80::1c:2%eth0]:9197/dmr", from), reached);
    assert_eq!(heard("http://[fe80::1c:3]:9197/dmr", from), None);
    assert_eq!(heard("http://192.0.2.10:9197/dmr", from), None);
    assert_eq!(
        heard("http://[2001:db8::5]:9197/dmr", "[2001:db8::5]:1900"),
        Some("http://[2001:db8::5]:9197/dmr".to_owned()),
        "where there's no zone to it"
    );
}

/// One on IPv4 and IPv6 both is read where it's on IPv4, while it's heard
/// of there, rather than each time it's heard over the other.
#[test]
fn a_renderer_on_both_ip_versions_is_reached_over_ipv4_while_it_is_there() {
    let mut directory = Directory::default();
    let now = Instant::now();
    let v4 = advert("uuid:tv", MEDIA_RENDERER);
    let v6 = Advert {
        location: "http://[fe80::1c:2%7]/dmr".into(),
        ..v4.clone()
    };
    let later = |seconds| now + Duration::from_secs(seconds);
    assert_eq!(asks(&mut directory, &v4, now), Some(v4.location.clone()));
    directory.described("uuid:tv", &v4.location, Ok(device("TV")));
    assert_eq!(asks(&mut directory, &v6, later(30)), None, "kept over IPv4");
    assert_eq!(asks(&mut directory, &v4, later(40)), None);
    assert_eq!(asks(&mut directory, &v6, later(90)), None, "IPv4's renewed");
    assert!(directory.expire(later(100)).is_empty(), "heard over IPv6");
    assert_eq!(
        asks(&mut directory, &v6, later(100)),
        Some(v6.location.clone()),
        "not heard over IPv4 since"
    );
    directory.described("uuid:tv", &v6.location, Ok(device("TV")));
    assert_eq!(
        asks(&mut directory, &v4, later(110)),
        Some(v4.location.clone()),
        "back on IPv4"
    );
    assert_eq!(
        asks(&mut directory, &v6, later(115)),
        None,
        "and kept there"
    );

    let failed = Err(crate::Error::protocol("not there"));
    assert_eq!(directory.described("uuid:tv", &v4.location, failed), None);
    assert_eq!(
        asks(&mut directory, &v6, later(120)),
        Some(v6.location.clone()),
        "read over IPv6 when it can't be over IPv4"
    );

    let mut directory = Directory::default();
    assert_eq!(asks(&mut directory, &v6, now), Some(v6.location.clone()));
    assert_eq!(asks(&mut directory, &v6, now), None);
    assert_eq!(
        directory.alive(&v4, now),
        Some(("uuid:tv".to_owned(), v4.location.clone())),
        "found on IPv6 first, and the same renderer over IPv4"
    );
}

/// Its IPv4 face, heard of about as soon as its IPv6 one, as a renderer
/// on both answers a search on both at once, is the same renderer, read
/// over IPv4; heard of any later, at an address it wasn't read at, it's a
/// renderer of its own.
#[test]
fn a_renderer_heard_over_ipv6_is_the_same_over_ipv4_heard_of_as_soon() {
    let now = Instant::now();
    let v6 = Advert {
        location: "http://[fe80::1c:2%7]/dmr".into(),
        ..advert("uuid:tv", MEDIA_RENDERER)
    };
    let v4 = advert("uuid:tv", MEDIA_RENDERER);
    let heard_over_ipv4 = |after: Duration| {
        let mut directory = Directory::default();
        asks(&mut directory, &v6, now);
        directory.described("uuid:tv", &v6.location, Ok(device("TV")));
        directory.alive(&v4, now + after).map(|(key, _)| key)
    };
    let just_before = BOTH_WITHIN - Duration::from_millis(1);
    assert_eq!(heard_over_ipv4(just_before), Some("uuid:tv".to_owned()));
    assert_eq!(
        heard_over_ipv4(BOTH_WITHIN),
        Some("uuid:tv at 192.0.2.10".to_owned()),
        "a while after"
    );
}

/// A host on IPv4 giving the UDN of a renderer known over IPv6 a while is
/// a renderer of its own, told apart by its address: casting by the UDN
/// still goes to the renderer, whose adverts are still heard, till it
/// lapses, and then to the host.
#[test]
fn a_host_on_ipv4_giving_the_udn_of_one_on_ipv6_is_a_renderer_of_its_own_till_it_lapses() {
    let mut directory = Directory::default();
    let now = Instant::now();
    let later = |seconds| now + Duration::from_secs(seconds);
    let v6 = Advert {
        location: "http://[2001:db8::5]/dmr".into(),
        ..advert("uuid:tv", MEDIA_RENDERER)
    };
    let other = Advert {
        location: "http://192.0.2.66/dmr".into(),
        ..advert("uuid:tv", MEDIA_RENDERER)
    };
    asks(&mut directory, &v6, now);
    directory.described("uuid:tv", &v6.location, Ok(device("TV")));

    let claimed = "uuid:tv at 192.0.2.66";
    assert_eq!(
        directory.alive(&other, later(30)),
        Some((claimed.to_owned(), other.location.clone()))
    );
    let mut impostor = device("TV");
    impostor.id = claimed.to_owned();
    assert_eq!(
        directory.described(claimed, &other.location, Ok(device("TV"))),
        Some(Found::Added(impostor))
    );
    assert_eq!(asks(&mut directory, &v6, later(40)), None, "still heard");
    assert_eq!(directory.entries["uuid:tv"].location, v6.location);

    assert_eq!(asks(&mut directory, &other, later(95)), None);
    directory.expire(later(100));
    assert_eq!(
        directory.entries["uuid:tv"].location, other.location,
        "the host once the renderer lapses"
    );
}

#[test]
fn an_advert_lasting_for_ever_lasts_a_day() {
    let notify = b"NOTIFY * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\n\
            CACHE-CONTROL: max-age=18446744073709551615\r\n\
            LOCATION: http://192.0.2.10/tv.xml\r\nNT: urn:schemas-upnp-org:device:MediaRenderer:1\r\n\
            NTS: ssdp:alive\r\nUSN: uuid:tv::urn:schemas-upnp-org:device:MediaRenderer:1\r\n\r\n";
    let Some(Message::Alive(tv)) = Message::parse(notify) else {
        panic!("an advert")
    };
    let mut directory = Directory::default();
    let now = Instant::now();
    assert!(asks(&mut directory, &tv, now).is_some());
    directory.described("uuid:tv", &tv.location, Ok(device("TV")));
    let day = now + LONGEST_AGE;
    assert!(directory.expire(day - Duration::from_secs(1)).is_empty());
    assert_eq!(directory.expire(day), [Found::Removed(device("TV"))]);
}

#[test]
fn a_renderer_that_cant_be_described_is_tried_again() {
    let mut directory = Directory::default();
    let tv = advert("uuid:tv", MEDIA_RENDERER);
    asks(&mut directory, &tv, Instant::now());
    assert_eq!(
        directory.described("uuid:tv", &tv.location, Err(crate::Error::protocol("no"))),
        None
    );
    assert_eq!(directory.byebye("uuid:tv"), [], "not found, so not gone");
    assert!(asks(&mut directory, &tv, Instant::now()).is_some());
}

/// However many renderers say they're at one address, it's described only
/// so many times a minute; but this computer's own loopback, as a fake
/// renderer's is.
#[test]
fn an_address_is_described_only_so_often() {
    let mut directory = Directory::default();
    let now = Instant::now();
    let at = |udn: &str, host: &str| Advert {
        location: format!("http://{host}:{}/dmr", udn.len()),
        ..advert(udn, MEDIA_RENDERER)
    };
    let tvs: Vec<_> = (0..=DESCRIBED_A_MINUTE)
        .map(|n| at(&format!("uuid:tv-{}", "x".repeat(n)), "192.0.2.10"))
        .collect();
    for tv in &tvs[..DESCRIBED_A_MINUTE] {
        assert!(asks(&mut directory, tv, now).is_some(), "{}", tv.udn);
    }
    let one_more = &tvs[DESCRIBED_A_MINUTE];
    assert_eq!(asks(&mut directory, one_more, now), None, "one too many");
    let elsewhere = at("uuid:elsewhere", "192.0.2.11");
    assert!(
        asks(&mut directory, &elsewhere, now).is_some(),
        "another address"
    );
    let moved = Advert {
        location: "http://192.0.2.10/moved".into(),
        ..elsewhere
    };
    assert_eq!(asks(&mut directory, &moved, now), None, "nor moving there");
    let later = now + MINUTE;
    assert!(
        asks(&mut directory, one_more, later).is_some(),
        "a minute on"
    );
    for n in 0..=2 * DESCRIBED_A_MINUTE {
        let fake = at(&format!("uuid:fake-{n}"), "127.0.0.1");
        assert!(asks(&mut directory, &fake, now).is_some(), "on loopback");
    }
    directory.expire(later + MINUTE);
    assert!(directory.addresses.0.is_empty(), "forgotten in time");
}

/// An address whose descriptions fail some times in a row is let be for
/// a while, as one an advert forged to point anywhere gives; one read
/// between failures starts them over.
#[test]
fn an_address_whose_descriptions_keep_failing_is_let_be() {
    let mut directory = Directory::default();
    let now = Instant::now();
    let tv = advert("uuid:tv", MEDIA_RENDERER);
    let fail = |directory: &mut Directory, at| {
        assert_eq!(asks(directory, &tv, at), Some(tv.location.clone()));
        let failed = Err(crate::Error::protocol("no"));
        directory.described("uuid:tv", &tv.location, failed);
    };
    for _ in 1..FAILS {
        fail(&mut directory, now);
    }
    assert_eq!(asks(&mut directory, &tv, now), Some(tv.location.clone()));
    directory.described("uuid:tv", &tv.location, Ok(device("TV")));
    directory.byebye("uuid:tv");
    for _ in 0..FAILS {
        fail(&mut directory, now);
    }
    assert_eq!(asks(&mut directory, &tv, now + REST / 2), None, "let be");
    directory.expire(now + REST / 2);
    assert_eq!(
        asks(&mut directory, &tv, now + REST / 2),
        None,
        "remembered"
    );
    let rested = now + REST;
    assert_eq!(
        asks(&mut directory, &tv, rested),
        Some(tv.location.clone()),
        "described again once rested"
    );
    let failed = Err(crate::Error::protocol("no"));
    directory.described("uuid:tv", &tv.location, failed);
    assert_eq!(
        asks(&mut directory, &tv, rested),
        Some(tv.location.clone()),
        "its failures counted over"
    );
}

/// Only so many addresses are remembered; past that, the one asked of
/// longest ago is forgotten for another, and each once there's nothing
/// to remember of it.
#[test]
fn past_the_most_addresses_the_one_asked_of_longest_ago_is_forgotten() {
    let mut directory = Directory::default();
    let now = Instant::now();
    let failed = || Err(crate::Error::protocol("no"));
    for n in 0..MAX_ADDRESSES {
        let tv = renderer_at(n);
        let asked = now + Duration::from_millis(n as u64);
        assert!(
            asks(&mut directory, &tv, asked).is_some(),
            "{}",
            tv.location
        );
        directory.described(&tv.udn, &tv.location, failed());
    }
    assert!(directory.entries.is_empty(), "none could be described");
    // As forged adverts pointing anywhere would have it, one switched on
    // later is still described.
    let then = now + Duration::from_secs(2);
    let one_more = renderer_at(MAX_ADDRESSES);
    assert!(asks(&mut directory, &one_more, then).is_some());
    assert_eq!(directory.addresses.0.len(), MAX_ADDRESSES);
    let first = IpAddr::from([10, 0, 0, 0]);
    assert!(!directory.addresses.0.contains_key(&first));
    directory.expire(then + REST);
    assert!(directory.addresses.0.is_empty(), "forgotten in time");
}

/// A byebye is taken only from where the renderer's adverts came from, as
/// anyone can send one; there still once it moves, or can't be read.
#[test]
fn a_renderer_says_byebye_only_from_where_it_is() {
    let mut directory = Directory::default();
    let now = Instant::now();
    let tv = advert("uuid:tv", MEDIA_RENDERER);
    let (there, elsewhere): (IpAddr, IpAddr) =
        ("192.0.2.10".parse().unwrap(), "192.0.2.66".parse().unwrap());
    asks(&mut directory, &tv, now);
    directory.described("uuid:tv", &tv.location, Ok(device("TV")));
    assert_eq!(directory.byebye_from("uuid:tv", elsewhere), []);
    assert_eq!(directory.devices(), [device("TV")], "kept");
    let failed = || Err(crate::Error::protocol("no"));
    directory.described("uuid:tv", &tv.location, failed());
    assert_eq!(
        directory.byebye_from("uuid:tv", there),
        [Found::Removed(device("TV"))]
    );

    // Moved once it can't be read where it was.
    let moved = Advert {
        location: "http://192.0.2.11/dmr".into(),
        ..tv.clone()
    };
    asks(&mut directory, &tv, now);
    directory.described("uuid:tv", &tv.location, Ok(device("TV")));
    asks(&mut directory, &tv, now + MINUTE);
    directory.described("uuid:tv", &tv.location, failed());
    assert!(asks(&mut directory, &moved, now + MINUTE).is_some());
    assert_eq!(directory.byebye_from("uuid:tv", there), [], "moved");
    assert_eq!(
        directory.byebye_from("uuid:tv", "192.0.2.11".parse().unwrap()),
        [Found::Removed(device("TV"))]
    );
    assert_eq!(directory.byebye_from("uuid:gone", there), []);
}

/// A byebye heard is taken from where its renderer is, not from elsewhere.
#[test]
fn a_byebye_heard_from_elsewhere_is_let_be() {
    let (found, mut told) = network::events::events();
    let socket = || UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut browsing = Browsing {
        network: Network::At(socket().local_addr().unwrap()),
        search: socket(),
        search_v6: None,
        listen: None,
        listen_v6: None,
        joined: HashSet::new(),
        joined_v6: HashSet::new(),
        directory: Directory::default(),
        describers: Describers::with(Vec::new()),
        found,
        clock: Clock::system(),
    };
    let tv = advert("uuid:tv", MEDIA_RENDERER);
    asks(&mut browsing.directory, &tv, Instant::now());
    (browsing.directory).described("uuid:tv", &tv.location, Ok(device("TV")));
    let byebye = || Message::Byebye {
        udn: "uuid:tv".into(),
        kind: MEDIA_RENDERER.into(),
    };
    browsing.heard(byebye(), "192.0.2.66".parse().unwrap());
    assert_eq!(browsing.directory.devices(), [device("TV")]);
    assert!(told.try_recv().is_err(), "nothing told");
    browsing.heard(byebye(), "192.0.2.10".parse().unwrap());
    assert!(browsing.directory.devices().is_empty());
    assert_eq!(told.try_recv().ok(), Some(Found::Removed(device("TV"))));
}

/// Its clock times its searches: one as it starts, the next once the
/// clock's stepped as far as each waits.
#[test]
fn a_browser_searches_by_its_clock() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let clock = Clock::stepped(Instant::now());
    let (_browser, _found) = Browser::start_at_with_clock(fake.search_at(), clock.clone()).unwrap();
    let searched = |count| {
        assert!(fake.wait_for(|state| state.searches >= count));
        assert_eq!(fake.state().searches, count);
    };
    searched(1);
    clock.step(SEARCH_AGAIN);
    searched(2);
    clock.step(SEARCH_EVERY);
    searched(3);
}
