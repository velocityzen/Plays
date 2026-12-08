use minisign::KeyPair;

use super::*;
use crate::tests::{Scratch, installs};

/// When the feeds here are made.
const NOW: u64 = 1_800_000_000;

fn key() -> Key {
    let pair = KeyPair::generate_unencrypted_keypair().unwrap();
    Key {
        secret: pair.sk,
        public: pair.pk,
    }
}

fn release(version: &str) -> Release {
    let whole = File {
        url: format!("{version}.update"),
        size: 10,
        sha256: hash::of(version.as_bytes()),
    };
    Release {
        version: Version::parse(version).unwrap(),
        published: NOW,
        notes: format!("## {version}"),
        downloads: BTreeMap::from([(
            "macos-aarch64".to_owned(),
            Download {
                whole,
                deltas: BTreeMap::new(),
            },
        )]),
    }
}

/// The versions in the feed `text`, read at `now`.
fn versions(text: &str, key: &Key, now: u64) -> Vec<String> {
    let releases = read(text, &key.keys().unwrap(), now).unwrap();
    releases
        .iter()
        .map(|release| release.version.to_string())
        .collect()
}

fn new_feed(key: &Key, days: u64) -> String {
    add(None, &release("0.1.0"), Some("plays"), key, None, NOW, days).unwrap()
}

#[test]
fn a_new_feed_has_the_release_for_the_app_for_as_many_days_as_said() {
    let key = key();
    let text = new_feed(&key, 30);
    assert_eq!(versions(&text, &key, NOW), ["0.1.0"]);
    let header = header(&text).unwrap();
    assert_eq!(
        (header.app.as_str(), header.published, header.expires),
        ("plays", NOW, NOW + 30 * DAY)
    );
}

#[test]
fn a_release_goes_first_and_the_earlier_lines_stay_as_they_were() {
    let key = key();
    let first = new_feed(&key, 30);
    let second = add(
        Some(&first),
        &release("0.2.0"),
        None,
        &key,
        None,
        NOW + DAY,
        30,
    )
    .unwrap();
    assert_eq!(versions(&second, &key, NOW + DAY), ["0.2.0", "0.1.0"]);
    assert_eq!(
        feed::release_lines(&second)[1..],
        feed::release_lines(&first)[..]
    );
}

#[test]
fn a_release_no_newer_than_the_latest_isnt_added() {
    let key = key();
    let text = add(
        Some(&new_feed(&key, 30)),
        &release("0.2.0"),
        None,
        &key,
        None,
        NOW,
        30,
    )
    .unwrap();
    for version in ["0.2.0", "0.1.5", "0.2.0-rc.1"] {
        let added = add(Some(&text), &release(version), None, &key, None, NOW, 30);
        assert_eq!(
            added.unwrap_err(),
            format!("{version} isn't newer than the feed's latest, 0.2.0")
        );
    }
}

#[test]
fn a_new_feed_needs_its_app_and_one_there_keeps_its_own() {
    let key = key();
    assert!(add(None, &release("0.1.0"), None, &key, None, NOW, 30).is_err());
    let text = new_feed(&key, 30);
    let other = add(
        Some(&text),
        &release("0.2.0"),
        Some("other"),
        &key,
        None,
        NOW,
        30,
    );
    assert_eq!(other.unwrap_err(), "the feed is plays's, not other's");
    assert!(
        add(
            Some(&text),
            &release("0.2.0"),
            Some("plays"),
            &key,
            None,
            NOW,
            30
        )
        .is_ok()
    );
}

#[test]
fn a_feed_whose_releases_dont_hold_isnt_signed() {
    let key = key();
    let text = add(
        Some(&new_feed(&key, 30)),
        &release("0.2.0"),
        None,
        &key,
        None,
        NOW,
        30,
    )
    .unwrap();
    let changed = text.replacen("## 0.1.0", "## 0.1.1", 1);
    assert!(add(Some(&changed), &release("0.3.0"), None, &key, None, NOW, 30).is_err());
    assert!(again(&changed, &key, None, NOW, 30).is_err());
}

#[test]
fn a_feed_signed_again_is_taken_for_longer_its_releases_as_they_were() {
    let key = key();
    let text = new_feed(&key, 1);
    let later = NOW + 2 * DAY;
    assert_eq!(
        read(&text, &key.keys().unwrap(), later).unwrap_err(),
        "the feed is out of date"
    );
    let signed = again(&text, &key, None, later, 30).unwrap();
    assert_eq!(versions(&signed, &key, later), ["0.1.0"]);
    assert_eq!(feed::release_lines(&signed), feed::release_lines(&text));
}

#[test]
fn a_feed_signed_with_a_new_key_has_each_line_signed_with_it() {
    let (old, new) = (key(), key());
    let text = add(
        Some(&new_feed(&old, 30)),
        &release("0.2.0"),
        None,
        &old,
        None,
        NOW,
        30,
    )
    .unwrap();
    // The app takes both, as it does while the old key is replaced.
    let both = Keys::parse(
        [old.public.to_base64(), new.public.to_base64()]
            .iter()
            .map(String::as_str),
    )
    .unwrap();
    let signed = again(&text, &new, Some(&both), NOW, 30).unwrap();
    assert_eq!(versions(&signed, &new, NOW), ["0.2.0", "0.1.0"]);
    assert!(read(&signed, &old.keys().unwrap(), NOW).is_err());
    let added = add(
        Some(&text),
        &release("0.3.0"),
        None,
        &new,
        Some(&both),
        NOW,
        30,
    )
    .unwrap();
    assert_eq!(versions(&added, &new, NOW), ["0.3.0", "0.2.0", "0.1.0"]);
}

#[test]
fn a_line_another_key_signed_is_signed_again_only_if_a_key_the_app_takes_did() {
    let (key, stranger) = (key(), key());
    let trusted = key.keys().unwrap();
    let text = new_feed(&key, 30);
    // A release of the stranger's put first, as whoever can change the
    // feed where it's kept, without the key, can.
    let theirs =
        feed::release_line(&release("0.2.0"), |text| stranger.sign(text, "plays")).unwrap();
    let mut lines = feed::release_lines(&text);
    lines.insert(0, theirs);
    let header = text.lines().next().unwrap();
    let changed = feed::join(header, &lines);

    let refused = again(&changed, &key, Some(&trusted), NOW, 30).unwrap_err();
    assert!(
        refused.starts_with("0.2.0 is signed with no key the app takes"),
        "{refused}"
    );
    let refused = again(&changed, &key, None, NOW, 30).unwrap_err();
    assert!(
        refused.starts_with("0.2.0 is signed with another key"),
        "{refused}"
    );
    let added = add(
        Some(&changed),
        &release("0.3.0"),
        None,
        &key,
        Some(&trusted),
        NOW,
        30,
    );
    assert!(added.is_err());
    // A key the app takes signs it as well as any.
    let both = Keys::parse(
        [key.public.to_base64(), stranger.public.to_base64()]
            .iter()
            .map(String::as_str),
    )
    .unwrap();
    let signed = again(&changed, &key, Some(&both), NOW, 30).unwrap();
    assert_eq!(versions(&signed, &key, NOW), ["0.2.0", "0.1.0"]);
}

#[test]
fn each_file_of_a_release_signed_anew_since_it_was_published_is_said() {
    let (old, new) = (key(), key());
    let published = new_feed(&old, 30);
    let signed = again(&published, &old, None, NOW, 30).unwrap();
    assert_eq!(changed(&signed, &published).unwrap(), Vec::<String>::new());
    // A release put in it: its files, whole and deltas.
    let mut release = release("0.2.0");
    let download = release.downloads.get_mut("macos-aarch64").unwrap();
    download.deltas.insert(
        "0.1.0".to_owned(),
        File {
            url: "0.1.0-to-0.2.0.update".to_owned(),
            size: 5,
            sha256: hash::of(b"delta"),
        },
    );
    let added = add(Some(&published), &release, None, &old, None, NOW, 30).unwrap();
    assert_eq!(
        changed(&added, &published).unwrap(),
        [
            format!(
                "0.2.0 macos-aarch64: 0.2.0.update, SHA-256 {}",
                hash::of(b"0.2.0")
            ),
            format!(
                "0.2.0 macos-aarch64 from 0.1.0: 0.1.0-to-0.2.0.update, SHA-256 {}",
                hash::of(b"delta")
            ),
        ]
    );
    // Each signed with a new key: every one, as a line another key signed
    // is, were it stolen.
    let both = Keys::parse(
        [old.public.to_base64(), new.public.to_base64()]
            .iter()
            .map(String::as_str),
    )
    .unwrap();
    let signed = again(&added, &new, Some(&both), NOW, 30).unwrap();
    assert_eq!(changed(&signed, &added).unwrap().len(), 3);
    // None published: every one.
    assert_eq!(changed(&added, "").unwrap().len(), 3);
}

/// In `scratch`, beside `installs`' update files: the delta from 0.1.0
/// to 0.2.0, and 0.2.0's notes.
fn release_files(scratch: &Scratch) {
    installs(scratch);
    let base = Some((scratch.join("old"), "0.1.0"));
    let base = base.as_ref().map(|(path, from)| (path.as_path(), *from));
    package::make(
        &scratch.join("new"),
        base,
        "0.2.0",
        3,
        &scratch.join("0.1.0-0.2.0.update"),
    )
    .unwrap();
    fs::write(scratch.join("notes.md"), "## 0.2.0\n\n- Plays more.\n\n").unwrap();
}

fn added(notes: &Path, updates: &[String], deltas: &[String]) -> Result<Release> {
    Added {
        notes,
        updates,
        deltas,
        url: Some("https://example.com/plays/"),
        app: None,
        built_by: None,
    }
    .release(NOW)
}

/// A `gh` in `scratch` that says a file is attested but one named forged,
/// and keeps what it's asked in `asked`.
#[cfg(unix)]
fn gh(scratch: &Scratch) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let gh = scratch.join("gh");
    let asked = scratch.join("asked");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\n\
         case \"$3\" in *forged*) echo 'no attestations found' >&2; exit 1;; esac\n",
        asked.display()
    );
    fs::write(&gh, script).unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    gh
}

#[cfg(unix)]
#[test]
fn each_update_file_is_attested_to_have_been_built_by_the_workflow_before_its_signed() {
    let scratch = Scratch::new();
    release_files(&scratch);
    let gh = gh(&scratch);
    let workflow = "velocityzen/Plays/.github/workflows/release.yml";
    let built_by = format!("{workflow}@0123abcd");
    let release = |updates: &[String], deltas: &[String]| {
        Added {
            notes: &scratch.join("notes.md"),
            updates,
            deltas,
            url: None,
            app: None,
            built_by: Some(BuiltBy::parse(&built_by, &gh).unwrap()),
        }
        .release(NOW)
    };
    let update = [format!("linux-x86_64={}", scratch.arg("0.2.0.update"))];
    let delta = [format!(
        "linux-x86_64={}",
        scratch.arg("0.1.0-0.2.0.update")
    )];
    assert!(release(&update, &delta).is_ok());
    let asked = fs::read_to_string(scratch.join("asked")).unwrap();
    let check = |file: &str| {
        format!(
            "attestation\nverify\n{}\n--repo\nvelocityzen/Plays\n--signer-workflow\n{workflow}\n\
             --source-digest\n0123abcd\n--deny-self-hosted-runners\n",
            scratch.join(file).display()
        )
    };
    assert_eq!(asked, check("0.2.0.update") + &check("0.1.0-0.2.0.update"));
    // One that isn't, whole or a delta, isn't signed.
    fs::copy(scratch.join("0.2.0.update"), scratch.join("forged.update")).unwrap();
    let forged = [format!("linux-x86_64={}", scratch.arg("forged.update"))];
    let refused = release(&forged, &[]).unwrap_err();
    assert!(
        refused.ends_with(&format!(
            "forged.update isn't attested to have been built by {workflow} at 0123abcd: \
             no attestations found"
        )),
        "{refused}"
    );
    fs::copy(
        scratch.join("0.1.0-0.2.0.update"),
        scratch.join("forged-delta.update"),
    )
    .unwrap();
    let forged = [format!(
        "linux-x86_64={}",
        scratch.arg("forged-delta.update")
    )];
    assert!(release(&update, &forged).is_err());
    // Nor with no gh to check.
    let none = scratch.join("no-gh");
    let checked = Added {
        notes: &scratch.join("notes.md"),
        updates: &update,
        deltas: &[],
        url: None,
        app: None,
        built_by: Some(BuiltBy::parse(&built_by, &none).unwrap()),
    }
    .release(NOW);
    assert!(
        checked
            .unwrap_err()
            .starts_with(&none.display().to_string())
    );
}

#[test]
fn where_files_are_built_is_a_workflow_at_a_commit() {
    let gh = Path::new("gh");
    let parsed = BuiltBy::parse("owner/repo/.github/workflows/release.yml@abc", gh).unwrap();
    assert_eq!(
        (parsed.workflow, parsed.repo, parsed.commit),
        (
            "owner/repo/.github/workflows/release.yml",
            "owner/repo",
            "abc"
        )
    );
    for refused in [
        "owner/repo/release.yml",
        "owner/repo@abc",
        "owner/repo/release.yml@",
        "/repo/x@abc",
    ] {
        assert!(BuiltBy::parse(refused, gh).is_err(), "{refused}");
    }
}

#[test]
fn a_release_is_of_its_update_files() {
    let scratch = Scratch::new();
    release_files(&scratch);
    let updates = [
        format!("macos-aarch64={}", scratch.arg("0.2.0.update")),
        format!("linux-x86_64={}", scratch.arg("0.2.0.update")),
    ];
    let deltas = [format!(
        "macos-aarch64={}",
        scratch.arg("0.1.0-0.2.0.update")
    )];
    let release = added(&scratch.join("notes.md"), &updates, &deltas).unwrap();
    assert_eq!(release.version, Version::new(0, 2, 0));
    assert_eq!(release.published, NOW);
    assert_eq!(release.notes, "## 0.2.0\n\n- Plays more.");
    let mac = &release.downloads["macos-aarch64"];
    let whole = scratch.join("0.2.0.update");
    assert_eq!(mac.whole.url, "https://example.com/plays/0.2.0.update");
    assert_eq!(mac.whole.size, fs::metadata(&whole).unwrap().len());
    assert_eq!(mac.whole.sha256, hash::of_file(&whole).unwrap());
    assert_eq!(mac.deltas.keys().collect::<Vec<_>>(), ["0.1.0"]);
    assert_eq!(
        mac.deltas["0.1.0"].url,
        "https://example.com/plays/0.1.0-0.2.0.update"
    );
    assert!(release.downloads["linux-x86_64"].deltas.is_empty());
}

#[test]
fn update_files_that_dont_make_a_release_say_why() {
    let scratch = Scratch::new();
    release_files(&scratch);
    let notes = scratch.join("notes.md");
    let whole = |platform: &str, version: &str| {
        format!("{platform}={}", scratch.arg(&format!("{version}.update")))
    };
    let delta = format!("macos-aarch64={}", scratch.arg("0.1.0-0.2.0.update"));
    let refused = [
        (vec![], vec![], "a release needs an update".to_owned()),
        (
            vec!["macos-aarch64".to_owned()],
            vec![],
            "macos-aarch64 isn't PLATFORM=FILE".to_owned(),
        ),
        (
            vec![
                whole("macos-aarch64", "0.2.0"),
                whole("linux-x86_64", "0.1.0"),
            ],
            vec![],
            format!(
                "{} is 0.1.0, and the others aren't",
                scratch.join("0.1.0.update").display()
            ),
        ),
        (
            vec![
                whole("macos-aarch64", "0.2.0"),
                whole("macos-aarch64", "0.2.0"),
            ],
            vec![],
            "macos-aarch64 has two updates".to_owned(),
        ),
        (
            vec![delta.clone()],
            vec![],
            format!(
                "{} is a delta from 0.1.0, not a whole update",
                scratch.join("0.1.0-0.2.0.update").display()
            ),
        ),
        (
            vec![whole("macos-aarch64", "0.2.0")],
            vec![whole("macos-aarch64", "0.1.0")],
            format!(
                "{} is a whole update, not a delta",
                scratch.join("0.1.0.update").display()
            ),
        ),
        (
            vec![whole("linux-x86_64", "0.2.0")],
            vec![delta.clone()],
            "macos-aarch64 has a delta, and no whole update".to_owned(),
        ),
    ];
    for (updates, deltas, why) in refused {
        let release = added(&notes, &updates, &deltas);
        assert_eq!(release.unwrap_err(), why, "{updates:?} {deltas:?}");
    }
}

#[test]
fn a_feed_taken_for_fewer_days_than_asked_is_to_be_signed_again() {
    let header = header(&new_feed(&key(), 30)).unwrap();
    assert_eq!(days_left(&header, NOW, 30), Ok(30));
    assert_eq!(days_left(&header, NOW + 20 * DAY, 10), Ok(10));
    assert_eq!(
        days_left(&header, NOW + 20 * DAY + 1, 10),
        Err("it's taken for 9 days more, fewer than 10: sign it again".into())
    );
}

#[test]
fn a_feed_is_verified_with_any_of_the_keys_given() {
    let scratch = Scratch::new();
    let (signer, other) = (key(), key());
    let text = add(
        None,
        &release("0.1.0"),
        Some("plays"),
        &signer,
        None,
        now(),
        30,
    )
    .unwrap();
    let feed = scratch.join("feed.jsonl");
    fs::write(&feed, text).unwrap();
    // A `.pub` file, and a key line alone.
    let other_pub = scratch.join("other.pub");
    fs::write(&other_pub, other.public.to_box().unwrap().to_bytes()).unwrap();
    let signer_line = scratch.join("signer.pub");
    fs::write(&signer_line, signer.public.to_base64()).unwrap();

    verify(&feed, &[other_pub.clone(), signer_line.clone()], 0, None).unwrap();
    verify(&feed, std::slice::from_ref(&signer_line), 29, None).unwrap();
    let refused = verify(&feed, &[other_pub], 0, None).unwrap_err();
    assert!(refused.ends_with("no key the app has made it"), "{refused}");
    let refused = verify(&feed, &[signer_line], 31, None).unwrap_err();
    assert!(
        refused.ends_with("fewer than 31: sign it again"),
        "{refused}"
    );
}
