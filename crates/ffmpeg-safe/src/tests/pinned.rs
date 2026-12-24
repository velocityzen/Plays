use std::os::unix::fs::PermissionsExt as _;

use super::*;
use crate::network_options;

const CERTIFICATE_TEXT: &str = "-----BEGIN CERTIFICATE-----\nMAA=\n-----END CERTIFICATE-----\n";

/// What `options` say of `key`.
fn said(options: &Dictionary, key: &CStr) -> Option<String> {
    crate::tag(options, key)
}

/// What a connection to `url` is opened with.
fn opened_with(url: &str) -> Dictionary<'static> {
    let mut options = network_options();
    pin_connection(url.as_bytes(), &mut options).unwrap();
    options
}

/// A connection to the URL it's pinned to takes the certificate from a file
/// that this user alone reaches, and may read files for it; the rest of
/// what it's opened with stays.
#[test]
fn a_connection_to_its_url_takes_the_certificate() {
    let url = "https://127.0.0.1:9/one/media.mkv";
    let held = Pinned::new(url, CERTIFICATE_TEXT);
    let options = opened_with(url);
    let file = PathBuf::from(said(&options, CERTIFICATE).unwrap());
    assert_eq!(fs::read_to_string(&file).unwrap(), CERTIFICATE_TEXT);
    let folder = file.parent().unwrap();
    let mode = fs::metadata(folder).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    assert_eq!(
        said(&options, WHITELIST).unwrap(),
        format!("{NETWORK_PROTOCOLS},file")
    );
    assert_eq!(
        said(&options, c"rw_timeout"),
        said(&network_options(), c"rw_timeout")
    );

    let again = opened_with(url);
    assert_eq!(
        said(&again, CERTIFICATE).unwrap(),
        file.to_str().unwrap(),
        "written once"
    );
    drop(held);
    assert!(!folder.exists(), "gone with it");
    assert_eq!(said(&opened_with(url), CERTIFICATE), None);
}

/// Any other URL is opened as ever, though it's at the same server.
#[test]
fn another_url_is_opened_as_ever() {
    let _held = Pinned::new("https://127.0.0.1:9/two/media.mkv", CERTIFICATE_TEXT);
    for url in [
        "https://127.0.0.1:9/two/media.mk",
        "https://127.0.0.1:9/two/media.mkv?a=b",
        "https://127.0.0.1:9/two/",
        "http://127.0.0.1:9/two/media.mkv",
        "",
    ] {
        let options = opened_with(url);
        assert_eq!(said(&options, CERTIFICATE), None, "{url}");
        assert_eq!(
            said(&options, WHITELIST).unwrap(),
            NETWORK_PROTOCOLS,
            "{url}"
        );
    }
}

/// A connection that reaches less than the network keeps to that, but for
/// the certificate's file.
#[test]
fn a_connection_reaches_no_more_than_it_did_but_files() {
    let url = "https://127.0.0.1:9/three/media.mkv";
    let _held = Pinned::new(url, CERTIFICATE_TEXT);
    let mut options = Dictionary::new();
    options.set("protocol_whitelist", "https,tls,tcp");
    pin_connection(url.as_bytes(), &mut options).unwrap();
    assert_eq!(said(&options, WHITELIST).unwrap(), "https,tls,tcp,file");
}

/// Of two certificates pinned to one URL, the last counts, and once it's
/// let go of, the one before it.
#[test]
fn the_last_certificate_pinned_to_a_url_counts() {
    let url = "https://127.0.0.1:9/four/media.mkv";
    let read = || {
        let file = said(&opened_with(url), CERTIFICATE).unwrap();
        fs::read_to_string(file).unwrap()
    };
    let first = Pinned::new(url, "first");
    let second = Pinned::new(url, "second");
    assert_eq!(read(), "second");
    drop(second);
    assert_eq!(read(), "first");
    let third = Pinned::new(url, "third");
    drop(first);
    assert_eq!(read(), "third");
    drop(third);
    assert!(pinned(url.as_bytes()).is_none());
}
