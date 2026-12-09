use std::net::{Ipv4Addr, TcpListener};
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection};
use serde_json::json;

use super::*;
use crate::proto::{HEARTBEAT, PLATFORM};

fn server_config() -> Arc<ServerConfig> {
    let made =
        rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).expect("a certificate");
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(made.signing_key.serialize_der()));
    let config = ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .expect("TLS 1.2 and 1.3")
        .with_no_client_auth()
        .with_single_cert(vec![made.cert.der().clone()], key)
        .expect("the certificate");
    Arc::new(config)
}

#[test]
fn what_comes_after_the_other_side_closes_is_dropped() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let address = listener.local_addr().expect("its address");
    let ping = CastMessage::json(PLATFORM, "sender-0", HEARTBEAT, &json!({"type": "PING"}));
    let sent = ping.clone();
    let (written, wrote) = mpsc::channel();
    thread::spawn(move || {
        let (mut tcp, _) = listener.accept().expect("the sender");
        let mut tls = ServerConnection::new(server_config()).expect("TLS");
        while tls.is_handshaking() {
            tls.complete_io(&mut tcp).expect("the handshake");
        }
        // A message, the goodbye, and then more than one read of TLS
        // takes, all in one write, so one read on the other side has it
        // all.
        tls.writer().write_all(&sent.frame()).expect("the message");
        tls.send_close_notify();
        let mut burst = Vec::new();
        while tls.wants_write() {
            tls.write_tls(&mut burst).expect("the records");
        }
        burst.extend([0x17; 6000]);
        tcp.write_all(&burst).expect("the burst");
        written.send(tcp).expect("the test");
    });
    let (_channel, mut incoming) = Channel::connect(&[address]).expect("a connection");
    let _tcp = wrote.recv().expect("the burst written");
    let (read, reads) = mpsc::channel();
    thread::spawn(move || {
        let _ = read.send(incoming.next().map_err(|err| err.to_string()));
        let _ = read.send(incoming.next().map_err(|err| err.to_string()));
    });
    let wait = Duration::from_secs(5);
    assert_eq!(reads.recv_timeout(wait), Ok(Ok(Some(ping))));
    assert_eq!(reads.recv_timeout(wait), Ok(Ok(None)));
}

#[test]
fn a_device_that_takes_nothing_more_is_given_up_on() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let address = listener.local_addr().expect("its address");
    let (shaken, hands) = mpsc::channel();
    thread::spawn(move || {
        let (mut tcp, _) = listener.accept().expect("the sender");
        let mut tls = ServerConnection::new(server_config()).expect("TLS");
        while tls.is_handshaking() {
            tls.complete_io(&mut tcp).expect("the handshake");
        }
        // Read nothing more, but keep the connection open.
        shaken.send(tcp).expect("the test");
    });
    let (channel, mut incoming) = Channel::connect(&[address]).expect("a connection");
    let _tcp = hands.recv().expect("the handshake");
    let padding = "x".repeat(60_000);
    let big = CastMessage::json(
        "sender-0",
        PLATFORM,
        HEARTBEAT,
        &json!({"type": "PING", "padding": padding}),
    );
    let (sent, sends) = mpsc::channel();
    thread::spawn(move || {
        // Far more than the sockets between hold.
        for _ in 0..4000 {
            if channel.send(&big).is_err() {
                let _ = sent.send(true);
                return;
            }
        }
        let _ = sent.send(false);
    });
    assert_eq!(
        sends.recv_timeout(Duration::from_secs(10)),
        Ok(true),
        "a write gave up"
    );
    let (read, reads) = mpsc::channel();
    thread::spawn(move || {
        let _ = read.send(matches!(incoming.next(), Ok(None) | Err(_)));
    });
    assert_eq!(
        reads.recv_timeout(Duration::from_secs(5)),
        Ok(true),
        "the reading half ended"
    );
}

#[test]
fn what_a_device_says_is_read_while_a_send_waits_for_it_to_take_more() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let address = listener.local_addr().expect("its address");
    let ping = CastMessage::json(PLATFORM, "sender-0", HEARTBEAT, &json!({"type": "PING"}));
    let sent = ping.clone();
    let (shaken, hands) = mpsc::channel();
    let (say, said) = mpsc::channel::<()>();
    thread::spawn(move || {
        let (mut tcp, _) = listener.accept().expect("the sender");
        let mut tls = ServerConnection::new(server_config()).expect("TLS");
        while tls.is_handshaking() {
            tls.complete_io(&mut tcp).expect("the handshake");
        }
        shaken.send(()).expect("the test");
        // Read nothing more, but say something once told to.
        said.recv().expect("the test");
        tls.writer().write_all(&sent.frame()).expect("the message");
        while tls.wants_write() {
            tls.write_tls(&mut tcp).expect("the records");
        }
        thread::sleep(Duration::from_secs(5));
    });
    let (channel, mut incoming) = Channel::connect(&[address]).expect("a connection");
    hands.recv().expect("the handshake");
    let padding = "x".repeat(60_000);
    let big = CastMessage::json(
        "sender-0",
        PLATFORM,
        HEARTBEAT,
        &json!({"type": "PING", "padding": padding}),
    );
    thread::spawn(move || {
        // Far more than the sockets between hold, till one gives up.
        for _ in 0..4000 {
            if channel.send(&big).is_err() {
                return;
            }
        }
    });
    // Long enough for the sockets to fill, but not for a write to give up.
    thread::sleep(WRITE_TIMEOUT / 5);
    let (read, reads) = mpsc::channel();
    thread::spawn(move || {
        let _ = read.send(incoming.next().map_err(|err| err.to_string()));
    });
    let told = Instant::now();
    say.send(()).expect("the device");
    assert_eq!(
        reads.recv_timeout(Duration::from_secs(5)),
        Ok(Ok(Some(ping)))
    );
    assert!(
        told.elapsed() < WRITE_TIMEOUT / 2,
        "read in {:?}, not after the send gave up",
        told.elapsed()
    );
}

/// A device that sends its side of the handshake a byte at a time, each
/// well within the time a read may wait, is given up on once the whole
/// handshake has taken as long as it may; one that shakes hands in time,
/// if slowly, is connected to, writes waiting as long as they may after
/// and reads as long as it takes.
#[test]
fn a_device_shaking_hands_a_byte_at_a_time_is_given_up_on_in_time() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let address = listener.local_addr().expect("its address");
    let (done, finished) = mpsc::channel::<()>();
    thread::spawn(move || {
        let (mut tcp, _) = listener.accept().expect("the sender");
        let mut hello = [0; 512];
        let _ = tcp.read(&mut hello);
        // A handshake record of 16 KB, said to come, and then a byte of it
        // every so often, for longer than the handshake may take.
        let _ = tcp.write_all(&[0x16, 0x03, 0x03, 0x40, 0x00]);
        for _ in 0..60 {
            if tcp.write_all(&[0]).is_err() || finished.try_recv().is_ok() {
                break;
            }
            thread::sleep(HANDSHAKE_TIMEOUT / 10);
        }
    });
    let start = Instant::now();
    let shaken = Channel::connect(&[address]);
    let took = start.elapsed();
    let _ = done.send(());
    let err = shaken.err().expect("given up on");
    assert_eq!(err.kind(), io::ErrorKind::TimedOut, "{err}");
    assert!(
        took >= HANDSHAKE_TIMEOUT && took < HANDSHAKE_TIMEOUT * 3,
        "{took:?}"
    );

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let address = listener.local_addr().expect("its address");
    thread::spawn(move || {
        let (mut tcp, _) = listener.accept().expect("the sender");
        thread::sleep(HANDSHAKE_TIMEOUT * 3 / 5);
        let mut tls = ServerConnection::new(server_config()).expect("TLS");
        while tls.is_handshaking() {
            tls.complete_io(&mut tcp).expect("the handshake");
        }
        thread::sleep(HANDSHAKE_TIMEOUT * 2);
    });
    let (channel, incoming) = Channel::connect(&[address]).expect("in time, if slowly");
    assert_eq!(channel.tcp.write_timeout().unwrap(), Some(WRITE_TIMEOUT));
    assert_eq!(incoming.tcp.read_timeout().unwrap(), None);
}
