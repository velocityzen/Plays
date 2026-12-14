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
    let mut next = || incoming.next().map_err(|err| err.to_string());
    assert_eq!(next(), Ok(Some(ping)));
    assert_eq!(next(), Ok(None));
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
    // Far more than the sockets between hold.
    let gave_up = (0..4000).any(|_| channel.send(&big).is_err());
    assert!(gave_up, "a write gave up");
    assert!(
        matches!(incoming.next(), Ok(None) | Err(_)),
        "the reading half ended"
    );
}

/// What the device says is read while a send waits for it to take more:
/// one held once it's sealed, as by a device that takes nothing, doesn't
/// hold up the reading half.
#[test]
fn what_a_device_says_is_read_while_a_send_waits_for_it_to_take_more() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let address = listener.local_addr().expect("its address");
    let ping = CastMessage::json(PLATFORM, "sender-0", HEARTBEAT, &json!({"type": "PING"}));
    let sent = ping.clone();
    let (say, said) = mpsc::channel::<()>();
    let device = thread::spawn(move || {
        let (mut tcp, _) = listener.accept().expect("the sender");
        let mut tls = ServerConnection::new(server_config()).expect("TLS");
        while tls.is_handshaking() {
            tls.complete_io(&mut tcp).expect("the handshake");
        }
        // Say something once told to, and keep the connection till the
        // test is over.
        said.recv().expect("the test");
        tls.writer().write_all(&sent.frame()).expect("the message");
        while tls.wants_write() {
            tls.write_tls(&mut tcp).expect("the records");
        }
        let _ = said.recv();
    });
    let (channel, mut incoming) = Channel::connect(&[address]).expect("a connection");
    let channel = Arc::new(channel);
    channel.held.lock().held = true;
    let pong = CastMessage::json("sender-0", PLATFORM, HEARTBEAT, &json!({"type": "PONG"}));
    let sending = {
        let channel = Arc::clone(&channel);
        thread::spawn(move || channel.send(&pong).is_ok())
    };
    channel.held.wait_until(|held| held.waiting == 1);
    say.send(()).expect("the device");
    assert_eq!(
        incoming.next().map_err(|err| err.to_string()),
        Ok(Some(ping)),
        "read while the send waits"
    );
    channel.held.lock().held = false;
    assert!(sending.join().unwrap(), "sent once let go");
    drop(say);
    device.join().expect("the device");
}

/// A device that sends its side of the handshake a byte at a time, each
/// well within the time a read may wait, is given up on once the whole
/// handshake has taken as long as it may; the test steps the clock it's
/// timed by.
#[test]
fn a_device_shaking_hands_a_byte_at_a_time_is_given_up_on_in_time() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let address = listener.local_addr().expect("its address");
    let clock = Clock::stepped(Instant::now());
    let (heard, hello) = mpsc::channel();
    let (byte, bytes) = mpsc::channel::<()>();
    thread::spawn(move || {
        let (mut tcp, _) = listener.accept().expect("the sender");
        let mut hello = [0; 512];
        let _ = tcp.read(&mut hello);
        // A handshake record of 16 KB, said to come, then a byte of it
        // each time the test says.
        let _ = tcp.write_all(&[0x16, 0x03, 0x03, 0x40, 0x00]);
        heard.send(()).expect("the test");
        while bytes.recv().is_ok() {
            if tcp.write_all(&[0]).is_err() {
                break;
            }
        }
    });
    let connecting = {
        let clock = clock.clone();
        thread::spawn(move || Channel::connect_timed_by(&[address], &clock).err())
    };
    hello.recv().expect("its hello");
    // Five bytes a tenth of the time apart, then one as the time's up,
    // after which it reads no more.
    for _ in 0..5 {
        clock.step(HANDSHAKE_TIMEOUT / 10);
        byte.send(()).expect("the device");
    }
    clock.step(HANDSHAKE_TIMEOUT / 2);
    byte.send(()).expect("the device");
    let err = connecting.join().unwrap().expect("given up on");
    assert_eq!(err.kind(), io::ErrorKind::TimedOut, "{err}");
}

/// A device that shakes hands in time, if slowly, is connected to: writes
/// then wait as long as they may, and reads as long as it takes.
#[test]
fn a_device_shaking_hands_slowly_but_in_time_is_connected_to() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let address = listener.local_addr().expect("its address");
    let clock = Clock::stepped(Instant::now());
    let (go, going) = mpsc::channel::<()>();
    let device = thread::spawn(move || {
        let (mut tcp, _) = listener.accept().expect("the sender");
        // Once most of the time it may take has gone.
        going.recv().expect("the test");
        let mut tls = ServerConnection::new(server_config()).expect("TLS");
        while tls.is_handshaking() {
            tls.complete_io(&mut tcp).expect("the handshake");
        }
        // Kept till the test is over.
        let _ = going.recv();
    });
    let connecting = {
        let clock = clock.clone();
        thread::spawn(move || Channel::connect_timed_by(&[address], &clock))
    };
    clock.step(HANDSHAKE_TIMEOUT * 3 / 5);
    go.send(()).expect("the device");
    let (channel, incoming) = connecting.join().unwrap().expect("in time, if slowly");
    assert_eq!(channel.tcp.write_timeout().unwrap(), Some(WRITE_TIMEOUT));
    assert_eq!(incoming.tcp.read_timeout().unwrap(), None);
    drop(go);
    device.join().expect("the device");
}
