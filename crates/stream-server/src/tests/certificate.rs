use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject as _;

use super::*;

/// PEM as what reads it wants it: one certificate, its base64 in short
/// lines, and no key.
#[test]
fn its_pem_is_one_certificate_and_no_key() {
    let made = Certificate::new([127, 0, 0, 1].into()).unwrap();
    let lines: Vec<&str> = made.pem().lines().collect();
    let (first, last) = (lines[0], lines[lines.len() - 1]);
    assert_eq!(first, "-----BEGIN CERTIFICATE-----");
    assert_eq!(last, "-----END CERTIFICATE-----");
    assert!(lines.iter().all(|line| line.len() <= LINE), "{lines:?}");
    assert_eq!(made.pem().matches("BEGIN").count(), 1, "{}", made.pem());
    let read: Vec<_> = CertificateDer::pem_slice_iter(made.pem().as_bytes()).collect();
    assert_eq!(read.len(), 1);
    assert!(read[0].is_ok());
}

/// Each is its own, for the same address too: none says who this is, nor
/// that it was made here before.
#[test]
fn each_certificate_is_its_own() {
    let address = "fe80::1".parse().unwrap();
    let made = [(); 3].map(|()| Certificate::new(address).unwrap().pem);
    assert_ne!(made[0], made[1]);
    assert_ne!(made[1], made[2]);
}

/// What's said of it to a log has nothing of its key.
#[test]
fn its_key_isnt_logged() {
    let made = Certificate::new([127, 0, 0, 1].into()).unwrap();
    assert_eq!(format!("{made:?}"), "Certificate { .. }");
}
