use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::capabilities::{Codec, Hdr, MOST_CHANNELS, MOST_PIXELS};

fn capabilities(tc: &TestCase) -> Capabilities {
    Capabilities {
        decodes: tc
            .draw(gs::vecs(gs::sampled_from(Codec::ALL.to_vec())).max_size(5))
            .into_iter()
            .collect(),
        hdr: tc
            .draw(gs::vecs(gs::sampled_from(Hdr::ALL.to_vec())).max_size(2))
            .into_iter()
            .collect(),
        screen: tc.draw(gs::optional(hegel::tuples!(
            gs::integers::<u32>().min_value(1).max_value(MOST_PIXELS),
            gs::integers::<u32>().min_value(1).max_value(MOST_PIXELS),
        ))),
        channels: tc.draw(gs::optional(
            gs::integers::<u16>().min_value(1).max_value(MOST_CHANNELS),
        )),
    }
}

/// Any receiver's advert, whatever it's called and whatever version it
/// says, is read back as that Plays: its id, its name and version as they
/// can be shown, the protocol it speaks, and what it can do.
#[hegel::test]
fn a_plays_is_read_back_from_its_advert(tc: TestCase) {
    let key: [u8; 32] = tc
        .draw(gs::binary().min_size(32).max_size(32))
        .try_into()
        .unwrap();
    let id = id_of(&key);
    let instance = tc.draw(gs::text().max_size(40));
    let version = tc.draw(gs::text().max_size(60));
    let capabilities = capabilities(&tc);
    let record = super::tests::record(&instance, &advert(&id, &version, &capabilities));
    let shown = network::shown_name(&version);
    assert_eq!(
        Peer::from_record(&record),
        Some(Peer {
            id,
            name: network::shown_name(&instance),
            addresses: vec![SocketAddr::new(
                IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20)),
                7100
            )],
            version: shown.chars().take(MOST_VERSION).collect(),
            protocol: PROTOCOL,
            capabilities,
        })
    );
}

/// A value for `key` as anyone might advertise it: often near what's read.
fn value(tc: &TestCase, key: &str) -> String {
    match key {
        "id" => tc.draw(hegel::one_of!(
            gs::from_regex(r"[0-9a-f]{16}").fullmatch(true),
            gs::from_regex(r"[0-9a-f]{15,17}").fullmatch(true),
            gs::from_regex(r"[0-9a-fA-F]{16}").fullmatch(true),
            gs::text().max_size(20),
        )),
        "pv" => tc.draw(hegel::one_of!(
            gs::sampled_from(
                ["0", "00", " 0 ", "1", " 2", "-1", "+3"]
                    .map(String::from)
                    .to_vec()
            ),
            gs::from_regex(r" ?-?[0-9]{1,11} ?").fullmatch(true),
            gs::text().max_size(8),
        )),
        _ => tc.draw(gs::text().max_size(60)),
    }
}

/// Whether `id` is one `id_of` could give: 16 digits of lowercase hex.
fn could_be_an_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// What protocol an advert says it speaks, by its `pv`: a number of 1 or
/// more, the first where it says none, and none to be read otherwise.
fn protocol_said(pv: Option<&String>) -> Option<u32> {
    match pv {
        None => Some(1),
        Some(pv) => pv.trim().parse::<u32>().ok().filter(|&pv| pv >= 1),
    }
}

/// An advert is a Plays only with an id `id_of` could give.
#[hegel::test]
fn an_advert_is_a_plays_only_with_an_id_id_of_could_give(tc: TestCase) {
    let id = value(&tc, "id");
    let record = super::tests::record("Den", &[("id".to_owned(), id.clone())]);
    assert_eq!(
        Peer::from_record(&record).map(|peer| peer.id),
        could_be_an_id(&id).then_some(id)
    );
}

/// A Plays speaks the protocol its advert says, or the first where it
/// says none; one that says a protocol that can't be read is no Plays.
#[hegel::test]
fn a_plays_speaks_the_protocol_its_advert_says(tc: TestCase) {
    let pv = tc.draw(gs::booleans()).then(|| value(&tc, "pv"));
    let mut txt = vec![("id".to_owned(), "0123456789abcdef".to_owned())];
    txt.extend(pv.clone().map(|pv| ("pv".to_owned(), pv)));
    let record = super::tests::record("Den", &txt);
    assert_eq!(
        Peer::from_record(&record).map(|peer| peer.protocol),
        protocol_said(pv.as_ref())
    );
}

/// Any advert is a Plays just where it has an id `id_of` could give, an
/// address, and a protocol version of 1 or more, or none; and what's read
/// of it is as it can be shown.
#[hegel::test]
fn any_advert_is_a_plays_only_with_an_id_an_address_and_a_protocol(tc: TestCase) {
    let txt: HashMap<String, String> = ["id", "pv", "v", "dec", "px", "zz"]
        .into_iter()
        .filter(|_| tc.draw(gs::weighted_booleans(0.7)))
        .map(|key| (key.to_owned(), value(&tc, key)))
        .collect();
    let mut record = super::tests::record(&tc.draw(gs::text().max_size(40)), &[]);
    record.txt = txt.clone();
    if tc.draw(gs::weighted_booleans(0.1)) {
        record.addresses.clear();
    }

    let protocol = protocol_said(txt.get("pv"));
    let is_plays = txt.get("id").is_some_and(|id| could_be_an_id(id))
        && !record.addresses.is_empty()
        && protocol.is_some();
    let read = Peer::from_record(&record);
    assert_eq!(read.is_some(), is_plays, "{txt:?}");
    if let Some(peer) = read {
        assert_eq!(Some(&peer.id), txt.get("id"));
        assert_eq!(Some(peer.protocol), protocol);
        assert_eq!(peer.name, network::shown_name(&record.instance));
        assert!(peer.version.chars().count() <= MOST_VERSION);
        assert!(!peer.version.chars().any(char::is_control));
    }
}
