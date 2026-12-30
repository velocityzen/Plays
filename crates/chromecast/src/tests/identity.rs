use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use network::clock::Clock;
use rustls::ServerConnection;
use serde_json::json;

use super::*;
use crate::certificate::Certificate;
use crate::proto::HEARTBEAT;

const KEY: &[u8] = include_bytes!("identity.pk8");

/// The one the key here makes, what a device with it that shows
/// `certificate` says to a challenge with `nonce`, and the key it proves.
pub(super) fn genuine(nonce: &[u8], certificate: &[u8]) -> (Response, Fingerprint) {
    let identity = Identity::new(KEY).expect("an identity");
    let challenge = Challenge {
        nonce: Some(nonce.to_vec()),
        hash: Some(SHA256),
    };
    let response = identity.answer(&challenge, certificate).expect("an answer");
    let key = EndEntityCert::try_from(&identity.certificate).expect("its certificate");
    let key = Fingerprint::of(&key.subject_public_key_info());
    (response, key)
}

/// A key is proven by what it signed of our number and the certificate the
/// device shows: not by what it signed for another, as something between
/// would pass on, nor by a certificate that anyone can have.
#[test]
fn a_key_is_proven_by_our_number_and_the_certificate_shown() {
    let (ours, shown) = ([1; NONCE], b"what it shows".as_slice());
    let (response, key) = genuine(&ours, shown);
    let of = |response: &Response| proven(response, &ours, shown);
    assert_eq!(of(&response), Ok(key));
    // The same key's, by another certificate made for it.
    assert_eq!(of(&genuine(&ours, shown).0), Ok(key));

    assert!(
        of(&genuine(&[2; NONCE], shown).0).is_err(),
        "another number"
    );
    assert!(of(&genuine(&ours, b"another's").0).is_err(), "passed on");
    type Wrong = (&'static str, fn(&mut Response));
    let wrong: [Wrong; 7] = [
        ("no number", |it| it.nonce = None),
        ("SHA-1, as none's said", |it| it.hash = None),
        ("another signature", |it| it.signature[0] ^= 1),
        ("no signature", |it| it.signature.clear()),
        ("no certificate", |it| it.certificate.clear()),
        ("half a certificate", |it| it.certificate.truncate(200)),
        ("a certificate of another kind of key", |it| {
            it.certificate = Certificate::new().unwrap().der().to_vec();
        }),
    ];
    for (what, change) in wrong {
        let mut response = response.clone();
        change(&mut response);
        assert!(of(&response).is_err(), "{what}");
    }
}

/// A device says it has nothing to prove which it is with, or none for
/// what's asked, and nothing to what's no challenge.
#[test]
fn a_device_without_an_identity_says_so() {
    let asked = |auth: &DeviceAuth| message(SENDER, PLATFORM, auth);
    let challenge = |hash| DeviceAuth {
        challenge: Some(Challenge {
            nonce: Some(vec![1; NONCE]),
            hash,
        }),
        ..DeviceAuth::default()
    };
    let identity = Identity::new(KEY).unwrap();
    let said = |hash, identity| {
        let answer = answer(&asked(&challenge(hash)), identity, b"shown").expect("an answer");
        assert_eq!(
            (answer.source_id.as_str(), answer.destination_id.as_str()),
            (PLATFORM, SENDER)
        );
        read(&answer)
    };
    assert!(said(Some(SHA256), Some(&identity)).response.is_some());
    for none in [said(Some(SHA256), None), said(None, Some(&identity))] {
        assert_eq!(none.response, None);
        assert_eq!(none.error, Some(Failure { kind: 0 }));
    }
    assert_eq!(answer(&asked(&DeviceAuth::default()), None, b""), None);
    assert!(Identity::new(&KEY[..100]).is_err());
}

/// A device that shows a certificate and does what `after` says once it
/// has the challenge, till the test lets go of its end.
fn device(
    after: impl FnOnce(&Outgoing, &CastMessage, &Certificate) + Send + 'static,
) -> (SocketAddr, JoinHandle<()>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let address = listener.local_addr().expect("its address");
    let device = thread::spawn(move || {
        let certificate = Certificate::new().expect("a certificate");
        let (tcp, _) = listener.accept().expect("the sender");
        let tls = ServerConnection::new(certificate.config().unwrap()).expect("TLS");
        let (outgoing, mut channel) =
            Channel::start(tcp, tls.into(), &Clock::system()).expect("the handshake");
        let Came::Message(asked) = channel.next(None).expect("the challenge") else {
            panic!("no challenge");
        };
        assert_eq!(asked.namespace, DEVICE_AUTH);
        assert_eq!((asked.payload_type, asked.payload_utf8.as_ref()), (1, None));
        after(&outgoing, &asked, &certificate);
        channel.close();
    });
    (address, device)
}

/// What the device at `address` is known by, one that's `known`, and the
/// certificate it showed.
fn known_by(
    address: SocketAddr,
    known: impl Fn(Fingerprint) -> Option<Fingerprint>,
    clock: &Clock,
) -> (Result<Fingerprint>, Fingerprint) {
    let (outgoing, mut channel, certificate) =
        Channel::connect_with_clock(&[address], clock).expect("a connection");
    let shown = Fingerprint::of(&certificate);
    let identity = of(&outgoing, &mut channel, &certificate, known(shown));
    (identity, shown)
}

/// One known by the certificate it shows is known by the key it proves from
/// then on, whatever it says before that.
#[test]
fn a_device_known_by_its_certificate_is_known_by_its_key_once_proven() {
    let (address, device) = device(|outgoing, asked, certificate| {
        let identity = Identity::new(KEY).unwrap();
        let answer = answer(asked, Some(&identity), certificate.der()).unwrap();
        // A length, then no message.
        outgoing.send_frame(vec![0, 0, 0, 1, 0xff]).unwrap();
        outgoing.send(&answer).unwrap();
    });
    let (identity, shown) = known_by(address, Some, &Clock::system());
    let (_, key) = genuine(&[], &[]);
    assert_eq!(identity.unwrap(), key);
    assert_ne!(key, shown);
    device.join().unwrap();
}

/// One that says nothing of which it is in time, whatever else it says, is
/// known by its certificate.
#[test]
fn a_device_that_doesnt_say_which_it_is_in_time_is_known_by_its_certificate() {
    let clock = Clock::stepped(Instant::now());
    let late = clock.clone();
    let (address, device) = device(move |outgoing, _, _| {
        late.until_waiting(1);
        late.step(PROOF_TIMEOUT);
        let ping = CastMessage::json(PLATFORM, SENDER, HEARTBEAT, &json!({"type": "PING"}));
        outgoing.send(&ping).unwrap();
    });
    let (identity, shown) = known_by(address, |_| None, &clock);
    assert_eq!(identity.unwrap(), shown);
    device.join().unwrap();
}

/// One gone before it says which it is may be any: it's not taken for
/// another than the one it was.
#[test]
fn a_device_gone_before_it_says_which_it_is_isnt_taken_for_another() {
    let (address, device) = device(|outgoing, _, _| outgoing.close());
    let (identity, _) = known_by(address, |_| Some(Fingerprint([7; 32])), &Clock::system());
    assert!(matches!(identity, Err(Error::Io(_))), "{identity:?}");
    device.join().unwrap();
}
