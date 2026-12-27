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
    certified().0
}

/// A device's side of TLS, with a certificate of its own, and the
/// certificate, as DER.
fn certified() -> (Arc<ServerConfig>, Vec<u8>) {
    let made =
        rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).expect("a certificate");
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(made.signing_key.serialize_der()));
    let certificate = made.cert.der().clone();
    let config = ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .expect("TLS 1.2 and 1.3")
        .with_no_client_auth()
        .with_single_cert(vec![certificate.clone()], key)
        .expect("the certificate");
    (Arc::new(config), certificate.to_vec())
}

/// A clock for a test to step, from now.
fn stepped() -> Clock {
    Clock::stepped(Instant::now())
}

/// A message from the sender.
fn ping() -> CastMessage {
    CastMessage::json("sender-0", PLATFORM, HEARTBEAT, &json!({"type": "PING"}))
}

/// A device at a port of its own that says back each message it's sent,
/// till the connection ends, and then what ended it.
fn echoing() -> (
    SocketAddr,
    thread::JoinHandle<std::result::Result<(), String>>,
) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let address = listener.local_addr().expect("its address");
    let device = thread::spawn(move || {
        let (tcp, _) = listener.accept().expect("the sender");
        let tls = ServerConnection::new(server_config()).expect("TLS");
        let (channel, mut incoming) =
            Channel::start(tcp, tls.into(), &Clock::system()).expect("the handshake");
        loop {
            match incoming.next() {
                Ok(Some(message)) => channel.send(&message).map_err(|err| err.to_string())?,
                Ok(None) => return Ok(()),
                Err(err) => return Err(err.to_string()),
            }
        }
    });
    (address, device)
}

/// A send held once its watch has begun, as by a device that takes
/// nothing, on a thread of its own: whether it went, once let go.
fn held_send(channel: &Arc<Channel>) -> thread::JoinHandle<bool> {
    channel.held.lock().held = true;
    let sending = {
        let channel = Arc::clone(channel);
        thread::spawn(move || channel.send(&ping()).is_ok())
    };
    channel.held.wait_until(|held| held.waiting == 1);
    sending
}

/// Let held sends go.
fn let_go(channel: &Channel) {
    channel.held.lock().held = false;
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
    let (_channel, mut incoming, _) =
        Channel::connect_with_clock(&[address], &stepped()).expect("a connection");
    let _tcp = wrote.recv().expect("the burst written");
    let mut next = || incoming.next().map_err(|err| err.to_string());
    assert_eq!(next(), Ok(Some(ping)));
    assert_eq!(next(), Ok(None));
}

/// A device that takes nothing more is given up on once a write has
/// waited for it as long as a write may, by the clock: the write the
/// system holds is ended, and the reading half. The test steps the clock
/// past each write under way, till the one the device takes nothing of.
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
    let clock = stepped();
    let (channel, mut incoming, _) =
        Channel::connect_with_clock(&[address], &clock).expect("a connection");
    let channel = Arc::new(channel);
    let _tcp = hands.recv().expect("the handshake");
    let padding = "x".repeat(60_000);
    let big = CastMessage::json(
        "sender-0",
        PLATFORM,
        HEARTBEAT,
        &json!({"type": "PING", "padding": padding}),
    );
    // Far more than the sockets between hold.
    let sending = {
        let channel = Arc::clone(&channel);
        thread::spawn(move || (0..4000).any(|_| channel.send(&big).is_err()))
    };
    loop {
        let writes = channel.watch.writes.wait_until(|writes| {
            writes.closed
                || writes
                    .under_way
                    .as_ref()
                    .is_some_and(|under| under.since + WRITE_TIMEOUT > clock.now())
        });
        let Some(under) = writes.under_way.clone().filter(|_| !writes.closed) else {
            break;
        };
        drop(writes);
        clock.step(under.since + WRITE_TIMEOUT - clock.now());
    }
    assert!(sending.join().unwrap(), "a write gave up");
    assert!(
        matches!(incoming.next(), Ok(None) | Err(_)),
        "the reading half ended"
    );
}

/// A write that waits as long as a write may, by the clock, for a device
/// that takes nothing of it has the connection shut, which ends the
/// reading half, and the write once it goes on.
#[test]
fn a_write_waiting_as_long_as_it_may_shuts_the_connection() {
    let (address, device) = echoing();
    let clock = stepped();
    let (channel, mut incoming, _) =
        Channel::connect_with_clock(&[address], &clock).expect("a connection");
    let channel = Arc::new(channel);
    let sending = held_send(&channel);
    clock.step(WRITE_TIMEOUT);
    assert!(
        matches!(incoming.next(), Ok(None) | Err(_)),
        "the reading half ended"
    );
    let_go(&channel);
    assert!(!sending.join().unwrap(), "the write failed");
    // The device has seen it end.
    let _ended = device.join().unwrap();
}

/// A write let go short of as long as a write may wait, by the clock,
/// goes; and once it's done, it isn't given up on, however far the clock
/// goes after.
#[test]
fn a_write_done_in_time_isnt_given_up_on_after() {
    let (address, _device) = echoing();
    let clock = stepped();
    let (channel, mut incoming, _) =
        Channel::connect_with_clock(&[address], &clock).expect("a connection");
    let channel = Arc::new(channel);
    let sending = held_send(&channel);
    clock.step(WRITE_TIMEOUT - Duration::from_millis(1));
    let_go(&channel);
    assert!(sending.join().unwrap(), "sent in time");
    let mut next = || incoming.next().map_err(|err| err.to_string());
    assert_eq!(next(), Ok(Some(ping())), "the device has it");
    clock.step(WRITE_TIMEOUT * 2);
    let pong = CastMessage::json("sender-0", PLATFORM, HEARTBEAT, &json!({"type": "PONG"}));
    channel.send(&pong).expect("still connected");
    assert_eq!(next(), Ok(Some(pong)), "the device has that too");
}

/// Let go of without being closed, a channel's watch ends, and with it
/// the last of the connection, which the device sees end: closed, or
/// reset for what was left unread.
#[test]
fn a_channel_let_go_of_ends_its_watch_and_its_connection() {
    let (address, device) = echoing();
    let (channel, incoming, _) =
        Channel::connect_with_clock(&[address], &stepped()).expect("a connection");
    drop((channel, incoming));
    let _ended = device.join().unwrap();
}

/// A device's channel to a sender that shakes hands and, in the same write
/// as the end of its side of the handshake, sends a message, and its
/// goodbye if `goodbye`; then nothing more, the connection kept open till
/// the test has the sender's end back.
fn told_with_the_end_of_the_handshake(
    goodbye: bool,
) -> (Channel, Incoming, thread::JoinHandle<TcpStream>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let address = listener.local_addr().expect("its address");
    let sender = thread::spawn(move || {
        let mut tcp = TcpStream::connect(address).expect("the device");
        let name = ServerName::IpAddress(address.ip().into());
        let config = client_config().expect("TLS");
        let mut tls = ClientConnection::new(config, name).expect("TLS");
        while tls.is_handshaking() {
            while tls.wants_write() {
                tls.write_tls(&mut tcp).expect("its hello");
            }
            tls.read_tls(&mut tcp).expect("the device's side");
            tls.process_new_packets().expect("the device's side");
        }
        tls.writer()
            .write_all(&ping().frame())
            .expect("the message");
        if goodbye {
            tls.send_close_notify();
        }
        let mut flight = Vec::new();
        while tls.wants_write() {
            tls.write_tls(&mut flight).expect("the records");
        }
        tcp.write_all(&flight).expect("the flight");
        tcp
    });
    let (tcp, _) = listener.accept().expect("the sender");
    let tls = ServerConnection::new(server_config()).expect("TLS");
    let (channel, incoming) = Channel::start(tcp, tls.into(), &stepped()).expect("the handshake");
    (channel, incoming, sender)
}

/// A message that comes in the same read as the end of the handshake,
/// which TLS takes in as it shakes hands, is read, though nothing more
/// comes after it: as a sender's first, sent at once, may.
#[test]
fn what_comes_with_the_end_of_the_handshake_is_read() {
    let (_channel, mut incoming, sender) = told_with_the_end_of_the_handshake(false);
    assert_eq!(
        incoming.next().map_err(|err| err.to_string()),
        Ok(Some(ping()))
    );
    let _tcp = sender.join().unwrap();
}

/// A goodbye that comes with the end of the handshake, after a message,
/// ends the reading half once the message is read, though the connection
/// is still open.
#[test]
fn a_goodbye_with_the_end_of_the_handshake_ends_the_reading_after_it() {
    let (_channel, mut incoming, sender) = told_with_the_end_of_the_handshake(true);
    let mut next = || incoming.next().map_err(|err| err.to_string());
    assert_eq!(next(), Ok(Some(ping())));
    assert_eq!(next(), Ok(None));
    let _tcp = sender.join().unwrap();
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
    let (channel, mut incoming, _) =
        Channel::connect_with_clock(&[address], &stepped()).expect("a connection");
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
        thread::spawn(move || Channel::connect_with_clock(&[address], &clock).err())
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
    assert!(
        matches!(&err, Error::Io(err) if err.kind() == io::ErrorKind::TimedOut),
        "{err}"
    );
}

/// A device that shakes hands in time, if slowly, is connected to: reads
/// and writes then wait as long as it takes, the watch on the writes
/// giving up on them in its place.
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
        thread::spawn(move || Channel::connect_with_clock(&[address], &clock))
    };
    clock.step(HANDSHAKE_TIMEOUT * 3 / 5);
    go.send(()).expect("the device");
    let (channel, incoming, _) = connecting.join().unwrap().expect("in time, if slowly");
    assert_eq!(channel.tcp.write_timeout().unwrap(), None);
    assert_eq!(incoming.tcp.read_timeout().unwrap(), None);
    drop(go);
    device.join().expect("the device");
}

#[test]
fn a_fingerprint_is_sha_256_written_as_hex_and_read_back() {
    let abc = Fingerprint::of(b"abc");
    let hex = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(abc.to_string(), hex);
    assert_eq!(hex.parse(), Ok(abc));
    assert_eq!(hex.to_uppercase().parse(), Ok(abc));
    let not = [
        String::new(),
        hex[..62].to_owned(),
        format!("{hex}00"),
        hex.replacen('b', "g", 1),
        format!("+a{}", &hex[2..]),
        format!("é{}", &hex[2..]),
    ];
    for text in not {
        assert!(text.parse::<Fingerprint>().is_err(), "{text}");
    }
}

/// A device that shakes hands with `config` on each of `connections`, at
/// a port of its own: whether each handshake finished.
fn shaking_hands(
    config: Arc<ServerConfig>,
    connections: usize,
) -> (SocketAddr, thread::JoinHandle<Vec<bool>>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let address = listener.local_addr().expect("its address");
    let device = thread::spawn(move || {
        (0..connections)
            .map(|_| {
                let (mut tcp, _) = listener.accept().expect("the sender");
                let mut tls = ServerConnection::new(Arc::clone(&config)).expect("TLS");
                while tls.is_handshaking() {
                    if tls.complete_io(&mut tcp).is_err() {
                        return false;
                    }
                }
                true
            })
            .collect()
    });
    (address, device)
}

/// Any certificate is taken, and comes back with the connection.
#[test]
fn the_certificate_a_device_shows_comes_with_the_connection() {
    let (config, certificate) = certified();
    let (address, device) = shaking_hands(config, 2);
    for _ in 0..2 {
        let (_channel, _, shown) =
            Channel::connect_with_clock(&[address], &stepped()).expect("a connection");
        assert_eq!(*shown, *certificate);
    }
    assert_eq!(device.join().unwrap(), [true, true]);
}

/// What's waited for comes after what else is said, which is passed over;
/// and once the time for it is up it's waited for no more, but what's said
/// after is still heard, however long it takes.
#[test]
fn one_message_is_waited_for_till_its_time_is_up() {
    let (address, device) = echoing();
    let clock = stepped();
    let (channel, mut incoming, _) =
        Channel::connect_with_clock(&[address], &clock).expect("a connection");
    let text = |text: &str| CastMessage::json("sender-0", PLATFORM, HEARTBEAT, &json!(text));
    let within = Duration::from_secs(5);
    channel.send(&ping()).unwrap();
    channel.send(&text("this")).unwrap();
    let found = incoming.within(within, &clock, |it| *it == text("this"));
    assert_eq!(found.unwrap(), Some(text("this")));
    assert_eq!(incoming.tcp.read_timeout().unwrap(), None);

    let waiting = {
        let clock = clock.clone();
        thread::spawn(move || {
            let found = incoming.within(within, &clock, |it| *it == text("that"));
            (found, incoming)
        })
    };
    // After the handshake's, and the first wait's.
    clock.until_deadlines(3);
    clock.step(within);
    channel.send(&ping()).unwrap();
    let (found, mut incoming) = waiting.join().unwrap();
    assert_eq!(found.unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert_eq!(incoming.tcp.read_timeout().unwrap(), None);
    channel.send(&text("that")).unwrap();
    // The ping is read by the wait that it had look again, or after it.
    let said = std::iter::from_fn(|| incoming.next().unwrap()).find(|it| *it != ping());
    assert_eq!(said, Some(text("that")));
    channel.close();
    let closed = incoming.within(within, &clock, |_| true);
    assert!(!matches!(closed, Ok(Some(_))), "{closed:?}");
    drop(incoming);
    let _ = device.join().unwrap();
}
