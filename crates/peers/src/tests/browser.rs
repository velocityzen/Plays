use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};

use super::*;
use crate::capabilities::{Codec, Hdr};

const ID: &str = "0123456789abcdef";

fn capabilities() -> Capabilities {
    Capabilities {
        decodes: [Codec::H264, Codec::Hevc].into(),
        hdr: [Hdr::Pq].into(),
        screen: Some((2560, 1440)),
        channels: Some(2),
    }
}

/// The record of an advert with `txt`, called `instance`.
pub(super) fn record(instance: &str, txt: &[(String, String)]) -> Record {
    Record {
        instance: instance.to_owned(),
        addresses: vec![IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20))],
        port: 7100,
        txt: txt.iter().cloned().collect::<HashMap<_, _>>(),
    }
}

fn with(txt: &[(String, String)], key: &str, value: Option<&str>) -> Vec<(String, String)> {
    let mut txt: Vec<_> = txt.iter().filter(|(k, _)| k != key).cloned().collect();
    if let Some(value) = value {
        txt.push((key.to_owned(), value.to_owned()));
    }
    txt
}

#[test]
fn a_plays_is_found_as_its_advert_says() {
    let txt = advert(ID, "1.4.0", &capabilities());
    let peer = Peer::from_record(&record("Living Room", &txt)).unwrap();
    assert_eq!(
        peer,
        Peer {
            id: ID.to_owned(),
            name: "Living Room".to_owned(),
            addresses: vec![SocketAddr::from(([192, 168, 1, 20], 7100))],
            version: "1.4.0".to_owned(),
            protocol: PROTOCOL,
            capabilities: capabilities(),
        }
    );
    assert_eq!(
        Plays::id(0, &record("Living Room", &txt)).as_deref(),
        Some(ID)
    );
}

#[test]
fn a_key_it_doesnt_know_is_kept_out() {
    let txt = advert(ID, "1.4.0", &capabilities());
    let more = with(&txt, "gpu", Some("lots"));
    assert_eq!(
        Peer::from_record(&record("Den", &more)),
        Peer::from_record(&record("Den", &txt))
    );
}

#[test]
fn an_older_or_newer_protocol_is_still_read() {
    let txt = advert(ID, "1.4.0", &capabilities());
    let read = |pv| Peer::from_record(&record("Den", &with(&txt, "pv", pv))).map(|p| p.protocol);
    assert_eq!(read(None), Some(1), "the first adverts may not say");
    assert_eq!(read(Some("1")), Some(1));
    assert_eq!(read(Some("7")), Some(7));
    assert_eq!(read(Some("0")), None);
    assert_eq!(read(Some("one")), None);
}

#[test]
fn an_advert_with_no_id_or_address_is_no_plays() {
    let txt = advert(ID, "1.4.0", &capabilities());
    for id in [
        None,
        Some(""),
        Some("0123456789ABCDEF"),
        Some("0123"),
        Some("0123456789abcdeg"),
    ] {
        let record = record("Den", &with(&txt, "id", id));
        assert_eq!(Peer::from_record(&record), None, "{id:?}");
        assert_eq!(Plays::id(0, &record), None, "{id:?}");
    }
    let mut nowhere = record("Den", &txt);
    nowhere.addresses.clear();
    assert_eq!(Peer::from_record(&nowhere), None);
}

#[test]
fn a_name_and_version_are_shown_without_what_cant_be_shown() {
    let txt = with(
        &advert(ID, "1.4.0", &capabilities()),
        "v",
        Some("\u{202e}1.4.0-and-a-great-deal-more-than-anyone-needs"),
    );
    let peer = Peer::from_record(&record(" Den\u{0}\n ", &txt)).unwrap();
    assert_eq!(peer.name, "Den");
    assert_eq!(peer.version, "1.4.0-and-a-great-deal-more-than");
}

#[test]
fn this_plays_own_advert_is_left_out_while_it_receives() {
    let id = id_of(&[42; 32]);
    let txt = advert(&id, "1.4.0", &capabilities());
    let record = record("Here", &txt);
    assert!(Plays::device(&[Some(&record)]).is_some());
    own(&id);
    own(&id);
    assert_eq!(Plays::device(&[Some(&record)]), None);
    disown(&id);
    assert_eq!(Plays::device(&[Some(&record)]), None, "another still runs");
    disown(&id);
    assert!(Plays::device(&[Some(&record)]).is_some());
    assert_eq!(Plays::device(&[None]), None);
}

#[test]
fn a_receivers_id_is_a_hash_of_its_key() {
    let id = id_of(&[1; 32]);
    assert!(is_id(&id), "{id}");
    assert_eq!(id, id_of(&[1; 32]));
    assert_ne!(id, id_of(&[2; 32]));
}

#[test]
fn one_claiming_anothers_id_is_kept_as_another() {
    let txt = advert(ID, "1.4.0", &capabilities());
    let peer = Peer::from_record(&record("Den", &txt)).unwrap();
    assert_eq!(Plays::claiming(peer, "claimed").id, "claimed");
}
