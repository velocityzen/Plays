use super::*;
use crate::cast::{Protocol, Shows};

fn info(id: &str, name: &str) -> DeviceInfo {
    DeviceInfo {
        id: id.into(),
        name: name.into(),
        bluetooth: false,
        built_in_speakers: false,
    }
}

fn picked(id: &str, name: &str) -> AudioDevice {
    AudioDevice {
        id: id.into(),
        name: name.into(),
    }
}

/// Each output listed, as its name, what it says, and whether it's
/// checked.
fn listed(outputs: &[Output]) -> Vec<(&str, Option<&str>, bool)> {
    outputs
        .iter()
        .map(|output| (output.device.name.as_str(), output.note(), output.checked))
        .collect()
}

fn tv(id: &str, name: &str) -> Device {
    Device {
        kind: Protocol::Dlna,
        id: id.into(),
        name: name.into(),
        shows: Shows::Video,
        address: "127.0.0.1:80".parse().unwrap(),
    }
}

#[test]
fn every_output_connected_is_listed_the_one_picked_checked() {
    let connected = [info("a", "Speakers"), info("b", "TV")];
    assert_eq!(
        listed(&outputs(&connected, None, None)),
        [("Speakers", None, false), ("TV", None, false)]
    );
    let tv = picked("b", "TV");
    let listed_tv = outputs(&connected, Some(&tv), None);
    assert_eq!(
        listed(&listed_tv),
        [("Speakers", None, false), ("TV", None, true)]
    );
    assert_eq!(listed_tv[1].device, tv, "picked as it was");
    assert_eq!(listed_tv[1].connected, Some(connected[1].clone()));
}

#[test]
fn the_screens_speakers_followed_are_checked_while_none_is_picked() {
    let connected = [info("a", "Speakers"), info("b", "TV")];
    let screen = picked("b", "TV");
    assert_eq!(
        listed(&outputs(&connected, None, Some(&screen))),
        [
            ("Speakers", None, false),
            ("TV", Some(FOLLOWS_SCREEN), true)
        ]
    );
    let speakers = picked("a", "Speakers");
    assert_eq!(
        listed(&outputs(&connected, Some(&speakers), Some(&screen))),
        [("Speakers", None, true), ("TV", None, false)],
        "one picked plays, not the screen's"
    );
}

#[test]
fn the_one_picked_is_listed_last_while_it_isnt_connected() {
    let connected = [info("a", "Speakers")];
    let tv = picked("b", "TV");
    let listed_tv = outputs(&connected, Some(&tv), None);
    assert_eq!(
        listed(&listed_tv),
        [("Speakers", None, false), ("TV", Some(NOT_CONNECTED), true)]
    );
    assert_eq!(listed_tv[1].connected, None);
    assert_eq!(
        listed(&outputs(&[], Some(&tv), None)),
        [("TV", Some(NOT_CONNECTED), true)],
        "with none connected"
    );
    // The screen's speakers, gone, aren't listed: none is checked.
    assert_eq!(
        listed(&outputs(&connected, None, Some(&tv))),
        [("Speakers", None, false)]
    );
    assert!(outputs(&[], None, None).is_empty());
}

#[test]
fn the_device_cast_to_stays_listed_while_it_isnt_found() {
    let (kitchen, den) = (tv("1", "Kitchen"), tv("2", "Den"));
    assert_eq!(
        devices(vec![kitchen.clone()], None),
        std::slice::from_ref(&kitchen),
        "as found"
    );
    assert_eq!(
        devices(vec![kitchen.clone(), den.clone()], Some(&den)),
        [kitchen.clone(), den.clone()],
        "found, not twice"
    );
    // Found again at another address, under another name: the same one.
    let renamed = Device {
        name: "Den TV".into(),
        address: "127.0.0.2:80".parse().unwrap(),
        ..den.clone()
    };
    assert_eq!(
        devices(vec![renamed.clone()], Some(&den)),
        [renamed],
        "the same, found"
    );
    assert_eq!(
        devices(vec![kitchen.clone()], Some(&den)),
        [kitchen, den.clone()],
        "lost, after those found"
    );
    assert_eq!(devices(Vec::new(), Some(&den)), [den], "found none");
}
