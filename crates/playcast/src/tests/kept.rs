use super::*;
use crate::speed::Speed;
use crate::testing::Scratch;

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
    Settings::default().write(&folder).unwrap();
    for name in [AIRPLAY, SETTINGS] {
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
    assert_eq!(names.len(), 2, "nothing left beside them: {names:?}");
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
