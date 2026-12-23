use std::fs;

use super::*;

fn fingerprint(byte: u8) -> Fingerprint {
    Fingerprint([byte; 32])
}

#[test]
fn a_device_is_known_by_the_certificate_kept_for_it_till_its_forgotten() {
    let certificates = Certificates::load(&Folder::default());
    assert_eq!(certificates.known("tv"), None);
    certificates.keep("tv", "Living Room", fingerprint(1));
    assert_eq!(certificates.known("tv"), Some(fingerprint(1)));
    assert_eq!(certificates.known("speaker"), None);
    certificates.forget("tv");
    assert_eq!(certificates.known("tv"), None);
    certificates.forget("tv");
}

#[test]
fn what_is_kept_is_read_back_from_the_folder() {
    let folder = Folder::for_test("cast-certificates");
    let certificates = Certificates::load(&folder);
    certificates.keep("tv", "Living Room", fingerprint(1));
    certificates.keep("speaker", "Kitchen", fingerprint(2));
    certificates.forget("speaker");
    let again = Certificates::load(&folder);
    assert_eq!(again.known("tv"), Some(fingerprint(1)));
    assert_eq!(again.known("speaker"), None);
    let text = fs::read_to_string(folder.file(FILE).unwrap()).unwrap();
    assert!(text.contains("Living Room"), "{text}");
    assert!(text.contains(&fingerprint(1).to_string()), "{text}");
}

/// A file that can't be read is taken for none, and kept aside; a
/// certificate in it that can't be read, for none kept for that device.
#[test]
fn what_cant_be_read_is_taken_for_nothing_known() {
    let folder = Folder::for_test("cast-certificates-unreadable");
    let file = folder.file(FILE).unwrap();
    files::write_whole(&file, b"not json").unwrap();
    let certificates = Certificates::load(&folder);
    assert_eq!(certificates.known("tv"), None);
    certificates.keep("tv", "Living Room", fingerprint(1));
    assert_eq!(
        Certificates::load(&folder).known("tv"),
        Some(fingerprint(1))
    );
    let aside = files::with_suffix(&file, ".bad");
    assert_eq!(fs::read(aside).unwrap(), b"not json");

    let mangled = r#"{"devices": {"tv": {"name": "Living Room", "certificate": "nope"}}}"#;
    files::write_whole(&file, mangled.as_bytes()).unwrap();
    assert_eq!(Certificates::load(&folder).known("tv"), None);
}
