use std::os::unix::fs::PermissionsExt as _;

use super::*;
use crate::network_options;

const CERTIFICATE_TEXT: &str = "-----BEGIN CERTIFICATE-----\nMAA=\n-----END CERTIFICATE-----\n";

/// What `options` say of `key`.
fn said(options: &Dictionary, key: &CStr) -> Option<String> {
    crate::tag(options, key)
}

/// What a connection that takes the certificate of `pinned` is opened with.
fn opened_with(pinned: &Pinned) -> Dictionary<'static> {
    let mut options = network_options();
    pinned.add_to(&mut options).unwrap();
    options
}

/// The file that the connections of `pinned` read the certificate from.
fn file_of(pinned: &Pinned) -> PathBuf {
    PathBuf::from(said(&opened_with(pinned), CERTIFICATE).unwrap())
}

/// A connection takes the certificate from a file that this user alone
/// reaches, and may read files for it; the rest of what it's opened with
/// stays. The file goes with the value.
#[test]
fn a_connection_takes_the_certificate_from_a_file() {
    let pinned = Pinned::new(CERTIFICATE_TEXT).unwrap();
    let options = opened_with(&pinned);
    let file = file_of(&pinned);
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
    assert_eq!(file_of(&pinned), file, "written once");
    drop(pinned);
    assert!(!folder.exists(), "gone with it");
}

/// A connection that reaches less than the network keeps to that, but for
/// the certificate's file.
#[test]
fn a_connection_reaches_no_more_than_it_did_but_files() {
    let pinned = Pinned::new(CERTIFICATE_TEXT).unwrap();
    let mut options = Dictionary::new();
    options.set("protocol_whitelist", "https,tls,tcp");
    pinned.add_to(&mut options).unwrap();
    assert_eq!(said(&options, WHITELIST).unwrap(), "https,tls,tcp,file");
}

/// Two connections at once, each told a certificate, take each its own, and
/// one goes on as the other is done.
#[test]
fn each_connection_has_a_certificate_of_its_own() {
    let [first, second] = ["first", "second"].map(|text| Pinned::new(text).unwrap());
    let read = |pinned: &Pinned| fs::read_to_string(file_of(pinned)).unwrap();
    assert_eq!([&first, &second].map(read), ["first", "second"]);
    drop(first);
    assert_eq!(read(&second), "second");
}

/// Where the file can't be written, there's an error, not a connection
/// without the certificate.
#[test]
fn a_certificate_that_cannot_be_written_is_an_error() {
    let here = Pinned::new(CERTIFICATE_TEXT).unwrap();
    let missing = here.folder.join("missing");
    let refused = Pinned::within(&missing, CERTIFICATE_TEXT).map(|_| ());
    assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::NotFound);
    let refused = Pinned::within(Path::new("a\0b"), CERTIFICATE_TEXT).map(|_| ());
    assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::InvalidInput);
}
