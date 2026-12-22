use super::*;
use crate::speed::Speed;
use crate::testing::Scratch;

fn controller(id: &str, byte: u8) -> Controller {
    Controller {
        id: id.into(),
        key: [byte; 32],
    }
}

fn paired(id: &str, byte: u8) -> Paired {
    Paired {
        id: id.into(),
        key: [byte; 32],
    }
}

#[test]
fn settings_are_kept_and_read_back() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let settings = Settings {
        device: Device::AppleTv3,
        name: "Bedroom".into(),
        sign_in: SignIn::Password,
        password: "hunter2".into(),
        speed: Speed::Limited(2_500_000.0),
        late: Late::at(0.4),
        plays: Capabilities {
            decodes: [Codec::Hevc, Codec::ProRes422].into(),
            hdr: [Hdr::Pq].into(),
            screen: Some((1920, 1080)),
            channels: Some(6),
        },
    };
    settings.write(&folder).unwrap();
    assert_eq!(Settings::read(&folder), settings);
    let unlimited = Settings {
        speed: Speed::Unlimited,
        ..settings
    };
    unlimited.write(&folder).unwrap();
    assert_eq!(Settings::read(&folder), unlimited);
}

#[test]
fn settings_not_kept_or_broken_are_the_defaults() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    assert_eq!(Settings::read(&folder), Settings::default());
    fs::create_dir_all(&scratch.0).unwrap();
    for broken in ["", "{", "[]", r#"{"device": "toaster"}"#] {
        fs::write(scratch.file(SETTINGS), broken).unwrap();
        assert_eq!(Settings::read(&folder), Settings::default(), "{broken}");
    }
}

/// Settings kept by an older PlayCast, with less in them, keep what they
/// say.
#[test]
fn settings_kept_in_part_keep_that_part() {
    let scratch = Scratch::new();
    fs::create_dir_all(&scratch.0).unwrap();
    fs::write(scratch.file(SETTINGS), r#"{"name": "Den"}"#).unwrap();
    let read = Settings::read(&scratch.folder());
    assert_eq!(read.name, "Den");
    assert_eq!(read.device, Settings::default().device);
    assert_eq!(read.plays, plays_default());
}

/// What it says it can do as a Plays is kept as its advert says it, and
/// read back as an advert is: what can't be read isn't said, and none of
/// it said, it can do nothing.
#[test]
fn what_a_plays_can_do_is_kept_as_its_advert_says_it() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let settings = Settings {
        device: Device::Plays,
        plays: plays_default(),
        ..Settings::default()
    };
    settings.write(&folder).unwrap();
    let text = fs::read_to_string(scratch.file(SETTINGS)).unwrap();
    let kept: serde_json::Value = serde_json::from_str(&text).unwrap();
    let said: serde_json::Map<String, serde_json::Value> = plays_default()
        .txt()
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value.into()))
        .collect();
    assert_eq!(kept["plays"], serde_json::Value::Object(said));
    assert_eq!(kept["device"], "plays");

    let written = r#"{"plays": {"dec": "hevc,mpeg2,av1", "hdr": "dv", "px": "huge", "ch": "0"}}"#;
    fs::write(scratch.file(SETTINGS), written).unwrap();
    let read = Settings::read(&folder).plays;
    assert_eq!(read.decodes, [Codec::Hevc, Codec::Av1].into());
    assert_eq!(
        (read.hdr.len(), read.screen, read.channels),
        (0, None, None)
    );
    fs::write(scratch.file(SETTINGS), r#"{"plays": {}}"#).unwrap();
    assert_eq!(Settings::read(&folder).plays, Capabilities::default());
}

/// Who it is as a Plays, and the senders paired with it by the names they
/// said, are kept and read back; with none kept, it's a new one that no
/// sender paired with, kept from then on.
#[test]
fn who_it_is_as_a_plays_is_kept_and_read_back() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let first = plays_identity(&folder);
    assert!(first.senders.is_empty());
    assert_eq!(plays_identity(&folder), first, "kept");
    let identity = PlaysIdentity {
        senders: vec![
            (controller("Laptop", 1), Some("Laptop".into())),
            (controller("Phone", 2), None),
        ],
        ..first
    };
    keep_plays_identity(&folder, &identity).unwrap();
    assert_eq!(plays_identity(&folder), identity);
    assert_ne!(PlaysIdentity::new().secret, identity.secret, "each its own");
}

/// A file that isn't who it is as a Plays, or whose keys aren't keys,
/// gives a new one, which is kept in its place.
#[test]
fn a_broken_plays_identity_gives_a_new_one_kept_in_its_place() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let old = PlaysIdentity {
        senders: vec![(controller("Laptop", 1), Some("Laptop".into()))],
        ..PlaysIdentity::new()
    };
    let broken_secret = |secret: String| KeptPlays {
        secret,
        ..KeptPlays::of(&old)
    };
    let broken_sender = |key: String| KeptPlays {
        senders: vec![KeptSender {
            id: "Laptop".into(),
            key,
            name: None,
        }],
        ..KeptPlays::of(&old)
    };
    let mut broken = vec!["not json".to_owned(), r#"{"senders": []}"#.to_owned()];
    for kept in [
        broken_secret("ab".repeat(31)),
        broken_secret("zz".repeat(32)),
        broken_sender("ab".repeat(33)),
        broken_sender("é".repeat(32)),
    ] {
        broken.push(serde_json::to_string(&kept).unwrap());
    }
    fs::create_dir_all(&scratch.0).unwrap();
    for broken in broken {
        fs::write(scratch.file(PLAYS), &broken).unwrap();
        let new = plays_identity(&folder);
        assert_ne!(new.secret, old.secret, "{broken}");
        assert!(new.senders.is_empty(), "{broken}");
        assert_eq!(plays_identity(&folder), new, "kept in place of {broken}");
    }
    keep_plays_identity(&folder, &old).unwrap();
    assert_eq!(plays_identity(&folder), old, "whole, it's read");
}

/// What DLNA senders know it by is a UUID made at random, kept and read
/// back.
#[test]
fn a_udn_is_made_once_and_kept() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let first = udn(&folder);
    assert!(is_udn(&first), "{first}");
    assert_eq!(udn(&folder), first, "kept");
    let other = new_udn();
    assert_ne!(other, first, "each its own");
    let version: Vec<char> = other.chars().collect();
    // After `uuid:`: version 4, made at random, of the usual variant.
    assert_eq!(version[5 + 14], '4', "{other}");
    assert!("89ab".contains(version[5 + 19]), "{other}");
}

/// Who it is on Google Cast is made at random, kept and read back.
#[test]
fn a_cast_identity_is_made_once_and_kept() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let first = CastIdentity::read(&folder).unwrap();
    assert_eq!(first.id.len(), 32, "{}", first.id);
    assert_eq!(CastIdentity::read(&folder).unwrap(), first, "kept");
    let other = CastIdentity::new().unwrap();
    assert!(other.id != first.id && other.certificate != first.certificate);
    other.keep(&folder);
    assert_eq!(CastIdentity::read(&folder).unwrap(), other);
}

/// A file that isn't as it's kept, or whose certificate and key aren't a
/// pair, gives a new one, kept in its place.
/// With a digit lost, what's kept in hex says nothing, rather than another
/// number.
#[test]
fn hex_with_a_digit_lost_says_nothing() {
    let key = [0xA7; 32];
    assert_eq!(unhex(&hex(&key)), Some(key));
    assert_eq!(unhex(&hex(&key)[1..]), None);
    assert_eq!(bytes("a70"), None);
}

#[test]
fn a_broken_cast_identity_gives_a_new_one_kept_in_its_place() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let old = CastIdentity::read(&folder).unwrap();
    let whole = |id: &str, certificate: &str, key: &str| {
        format!(r#"{{"id": "{id}", "certificate": "{certificate}", "key": "{key}"}}"#)
    };
    let id = old.id.as_str();
    let certificate = hex(old.certificate.der());
    let key = hex(old.certificate.key());
    let another = hex(CastIdentity::new().unwrap().certificate.key());
    let broken = [
        "not json".to_owned(),
        r#"{"id": 5}"#.to_owned(),
        whole(&id[1..], &certificate, &key),
        whole(&format!("{}g", &id[1..]), &certificate, &key),
        whole(id, &certificate[1..], &key),
        whole(id, &certificate, &another),
        whole(id, &certificate, &format!("+{}", &key[1..])),
        whole(id, &certificate, "é"),
        whole(id, "", ""),
    ];
    for broken in broken {
        fs::write(scratch.file(CHROMECAST), &broken).unwrap();
        let new = CastIdentity::read(&folder).unwrap();
        assert!(new.id.len() == 32 && new != old, "{broken}");
        let kept = CastIdentity::read(&folder).unwrap();
        assert_eq!(kept, new, "kept in place of {broken}");
    }
    fs::write(scratch.file(CHROMECAST), whole(id, &certificate, &key)).unwrap();
    assert_eq!(
        CastIdentity::read(&folder).unwrap(),
        old,
        "whole, it's read"
    );
}

/// A file that isn't as it's kept, or whose UDN isn't one, gives a new
/// one, kept in its place.
#[test]
fn a_broken_udn_gives_a_new_one_kept_in_its_place() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let old = udn(&folder);
    let bare = old.strip_prefix("uuid:").unwrap();
    let broken = [
        "not json".to_owned(),
        r#"{"udn": 5}"#.to_owned(),
        r#"{"udn": ""}"#.to_owned(),
        format!(r#"{{"udn": "{bare}"}}"#),
        format!(r#"{{"udn": "uuid:{}"}}"#, &bare[1..]),
        format!(r#"{{"udn": "{old}0"}}"#),
        format!(r#"{{"udn": "uuid:{}"}}"#, bare.replace('-', "0")),
        format!(r#"{{"udn": "uuid:{}g"}}"#, &bare[..35]),
    ];
    for broken in broken {
        fs::write(scratch.file(DLNA), &broken).unwrap();
        let new = udn(&folder);
        assert!(is_udn(&new) && new != old, "{broken}: {new}");
        assert_eq!(udn(&folder), new, "kept in place of {broken}");
    }
}

#[test]
fn a_layout_is_kept_and_read_back() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let layout = Layout {
        folded: ["Identity".to_owned(), "Paired senders".to_owned()].into(),
        log: false,
        left: false,
        right: true,
    };
    layout.write(&folder).unwrap();
    assert_eq!(Layout::read(&folder), layout);
}

/// A panel shown or hidden says so, and whether that changed it; the
/// others are as they were.
#[test]
fn a_panel_is_shown_or_hidden() {
    for pane in Pane::ALL {
        let mut layout = Layout::default();
        assert!(layout.shows(pane), "{pane:?}");
        assert!(!layout.show(pane, true), "already shown");
        assert!(layout.show(pane, false));
        assert!(!layout.shows(pane), "{pane:?}");
        assert!(!layout.show(pane, false), "already hidden");
        let others = Pane::ALL.into_iter().filter(|&other| other != pane);
        for other in others {
            assert!(layout.shows(other), "{other:?} with {pane:?} hidden");
        }
        assert!(layout.show(pane, true));
        assert_eq!(layout, Layout::default());
    }
}

/// Not kept, or broken, every group is open and every panel shows.
#[test]
fn a_layout_not_kept_or_broken_is_all_open() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let open = Layout {
        folded: BTreeSet::new(),
        log: true,
        left: true,
        right: true,
    };
    assert_eq!(Layout::read(&folder), open);
    fs::create_dir_all(&scratch.0).unwrap();
    for broken in ["", "{", "[]", r#"{"folded": "Device"}"#] {
        fs::write(scratch.file(LAYOUT), broken).unwrap();
        assert_eq!(Layout::read(&folder), open, "{broken}");
    }
}

#[test]
fn an_identity_and_its_pairings_are_kept_and_read_back() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let identity = Identity {
        paired: vec![paired("Plays", 1), paired("iPhone", 2)],
        ..Identity::new()
    };
    keep_airplay_identity(&folder, &identity).unwrap();
    assert_eq!(airplay_identity(&folder), identity);
}

/// With none kept, it's a new one, kept from then on.
#[test]
fn with_no_identity_kept_a_new_one_is_and_stays() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let first = airplay_identity(&folder);
    assert!(first.paired.is_empty());
    assert_eq!(airplay_identity(&folder), first);
}

/// A file that isn't an identity, or one whose keys aren't keys, gives a
/// new one, which is kept in its place.
#[test]
fn a_broken_identity_gives_a_new_one_kept_in_its_place() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let old = Identity {
        paired: vec![paired("Plays", 1)],
        ..Identity::new()
    };
    let broken_key = |key: String| KeptIdentity {
        key,
        ..KeptIdentity::of(&old)
    };
    let broken_pairing = |key: String| KeptIdentity {
        paired: vec![KeptPaired {
            id: "Plays".into(),
            key,
        }],
        ..KeptIdentity::of(&old)
    };
    let mut broken = vec!["not json".to_owned(), format!(r#"{{"id": "{}"}}"#, old.id)];
    for kept in [
        broken_key("ab".repeat(31)),
        broken_key("ab".repeat(33)),
        broken_key("zz".repeat(32)),
        broken_pairing("é".repeat(32)),
        broken_pairing("ab".repeat(31)),
    ] {
        broken.push(serde_json::to_string(&kept).unwrap());
    }
    fs::create_dir_all(&scratch.0).unwrap();
    for broken in broken {
        fs::write(scratch.file(AIRPLAY), &broken).unwrap();
        let new = airplay_identity(&folder);
        assert_ne!(new.id, old.id, "{broken}");
        assert!(new.paired.is_empty(), "{broken}");
        assert_eq!(airplay_identity(&folder), new, "kept in place of {broken}");
    }
    keep_airplay_identity(&folder, &old).unwrap();
    assert_eq!(airplay_identity(&folder), old, "whole, it's read");
}

#[cfg(unix)]
#[test]
fn what_is_kept_is_the_users_alone() {
    use std::os::unix::fs::PermissionsExt;

    let scratch = Scratch::new();
    let folder = scratch.folder();
    airplay_identity(&folder);
    plays_identity(&folder);
    Settings::default().write(&folder).unwrap();
    for name in [AIRPLAY, PLAYS, SETTINGS] {
        let mode = fs::metadata(scratch.file(name))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "{name}");
    }
    let names: Vec<_> = fs::read_dir(&scratch.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names.len(), 3, "nothing left beside them: {names:?}");
}

/// Where the folder can't be made, nothing is kept, and it says so.
#[test]
fn a_folder_that_cannot_be_made_keeps_nothing() {
    let scratch = Scratch::new();
    fs::create_dir_all(&scratch.0).unwrap();
    let file = scratch.file("a file");
    fs::write(&file, "").unwrap();
    let folder = Folder::at(file.join("playcast"));
    assert!(Settings::default().write(&folder).is_err());
    let identity = airplay_identity(&folder);
    assert_ne!(airplay_identity(&folder), identity, "none kept");
}
