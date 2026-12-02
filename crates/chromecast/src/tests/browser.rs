use network::mdns::Directory;

use super::*;
use crate::device::tests::{google_tv, speaker};

/// `_googlecast._tcp`, the one service browsed.
const SERVICE: usize = 0;

#[test]
fn devices_come_change_and_go() {
    let mut directory = Directory::<Cast>::default();
    let found = directory.resolved(SERVICE, "tv".into(), google_tv());
    let [Found::Added(tv)] = found.as_slice() else {
        panic!("a new device")
    };
    assert_eq!(
        directory.resolved(SERVICE, "tv".into(), google_tv()),
        [],
        "the same again changes nothing"
    );
    let mut idle = google_tv();
    idle.txt.insert("rs".into(), String::new());
    let found = directory.resolved(SERVICE, "tv".into(), idle);
    let [Found::Changed(changed)] = found.as_slice() else {
        panic!("what it shows changed")
    };
    assert_eq!(changed.id, tv.id);
    assert_eq!(changed.showing, None);

    directory.resolved(SERVICE, "kitchen".into(), speaker());
    assert_eq!(directory.devices().len(), 2);
    let found = directory.removed(SERVICE, "tv");
    let [Found::Removed(gone)] = found.as_slice() else {
        panic!("gone with its record")
    };
    assert_eq!(gone.id, tv.id);
    assert_eq!(directory.removed(SERVICE, "tv"), []);
    assert_eq!(directory.devices().len(), 1);
}

#[test]
fn a_renamed_device_changes_and_keeps_its_id() {
    let mut directory = Directory::<Cast>::default();
    directory.resolved(SERVICE, "old name".into(), speaker());
    let mut renamed = speaker();
    renamed.txt.insert("fn".into(), "Pantry".into());
    let found = directory.resolved(SERVICE, "new name".into(), renamed);
    let [Found::Changed(device)] = found.as_slice() else {
        panic!("a new name for the same device")
    };
    assert_eq!(device.name, "Pantry");
    assert_eq!(
        directory.removed(SERVICE, "old name"),
        [],
        "the old name going changes nothing"
    );
    assert_eq!(directory.devices().len(), 1);
}

#[test]
fn another_host_claiming_a_device_s_id_is_a_device_of_its_own() {
    let mut directory = Directory::<Cast>::default();
    directory.resolved(SERVICE, "tv".into(), google_tv());
    let mut impostor = google_tv();
    impostor.addresses = vec!["192.168.1.66".parse().unwrap()];
    let found = directory.resolved(SERVICE, "impostor".into(), impostor);
    let [Found::Added(added)] = found.as_slice() else {
        panic!("not the TV changed, but another device: {found:?}")
    };
    let tv = google_tv();
    let id = tv.txt("id").unwrap();
    assert_eq!(added.id, format!("{id} at 192.168.1.66"));
    let devices = directory.devices();
    let first = devices.iter().find(|device| device.id == id).unwrap();
    assert!(
        first
            .addresses
            .iter()
            .all(|address| address.ip().to_string() != "192.168.1.66"),
        "the TV is where it was: {:?}",
        first.addresses
    );
}
