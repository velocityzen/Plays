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
        let (outgoing, mut channel) =
            Channel::start(tcp, tls.into(), &Clock::system()).expect("the handshake");
        loop {
            match next(&mut channel)? {
                Came::Message(message) => outgoing.send(&message).expect("its own channel"),
                Came::Late | Came::Closed => return Ok(()),
            }
        }
    });
    (address, device)
}

/// The next message, waited for as long as it takes.
fn next(channel: &mut Channel) -> std::result::Result<Came, String> {
    channel.next(None).map_err(|err| err.to_string())
}

/// More, in one message, than the sockets between two ends hold.
const MUCH: usize = 24 << 20;

/// A device at a port of its own that takes nothing till the test says,
/// then `MUCH`, all the while it's there; it says `ping` each time it's
/// told to.
struct Slow {
    address: SocketAddr,
    /// Has it say something, or take what it's sent.
    told: mpsc::Sender<Tell>,
    did: mpsc::Receiver<()>,
    device: thread::JoinHandle<()>,
}

enum Tell {
    Say,
    Take,
}

impl Slow {
    fn start() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        let address = listener.local_addr().expect("its address");
        let (told, tells) = mpsc::channel();
        let (done, did) = mpsc::channel();
        let device = thread::spawn(move || {
            let (mut tcp, _) = listener.accept().expect("the sender");
            let mut tls = ServerConnection::new(server_config()).expect("TLS");
            while tls.is_handshaking() {
                tls.complete_io(&mut tcp).expect("the handshake");
            }
            for tell in tells {
                let mut stream = rustls::Stream::new(&mut tls, &mut tcp);
                match tell {
                    Tell::Say => stream.write_all(&ping().frame()).expect("the message"),
                    Tell::Take => {
                        let mut taken = vec![0; MUCH];
                        stream.read_exact(&mut taken).expect("what it's sent");
                    }
                }
                done.send(()).expect("the test");
            }
        });
        Self {
            address,
            told,
            did,
            device,
        }
    }

    /// Have it do `tell`, and be back once it has.
    fn tell(&self, tell: Tell) {
        self.told.send(tell).expect("the device");
        self.did.recv().expect("the device");
    }

    fn end(self) {
        drop(self.told);
        self.device.join().expect("the device");
    }
}

/// `channel` waiting for its next message on a thread of its own, by
/// `until`; and itself, back.
fn waits(
    mut channel: Channel,
    until: Option<Instant>,
) -> thread::JoinHandle<(io::Result<Came>, Channel)> {
    thread::spawn(move || (channel.next(until), channel))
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
    let (_outgoing, mut channel, _) =
        Channel::connect_with_clock(&[address], &stepped()).expect("a connection");
    let _tcp = wrote.recv().expect("the burst written");
    assert_eq!(next(&mut channel), Ok(Came::Message(ping)));
    assert_eq!(next(&mut channel), Ok(Came::Closed));
}

/// A device that takes nothing more is given up on once a write has
/// waited for it as long as a write may, by the clock, and no sooner;
/// nothing is sent to it from then on.
#[test]
fn a_device_that_takes_nothing_more_is_given_up_on() {
    let device = Slow::start();
    let clock = stepped();
    let (outgoing, channel, _) =
        Channel::connect_with_clock(&[device.address], &clock).expect("a connection");
    outgoing.send_frame(vec![0; MUCH]).unwrap();
    let waiting = waits(channel, None);
    clock.until_waiting(1);
    clock.step(WRITE_TIMEOUT - Duration::from_millis(1));
    clock.until_waiting(1);
    assert!(!waiting.is_finished(), "it has a while yet");
    clock.step(Duration::from_millis(1));
    let (gave_up, channel) = waiting.join().unwrap();
    assert_eq!(gave_up.unwrap_err().kind(), io::ErrorKind::TimedOut);
    drop(channel);
    assert!(outgoing.send(&ping()).is_err());
    device.end();
}

/// A write the device takes short of as long as a write may wait, by the
/// clock, goes; and once it's done, it isn't given up on, however far the
/// clock goes after.
#[test]
fn a_write_done_in_time_isnt_given_up_on_after() {
    let device = Slow::start();
    let clock = stepped();
    let (outgoing, channel, _) =
        Channel::connect_with_clock(&[device.address], &clock).expect("a connection");
    outgoing.send_frame(vec![0; MUCH]).unwrap();
    let waiting = waits(channel, None);
    clock.until_waiting(1);
    clock.step(WRITE_TIMEOUT - Duration::from_millis(1));
    device.tell(Tell::Take);
    device.tell(Tell::Say);
    let (came, channel) = waiting.join().unwrap();
    assert_eq!(came.unwrap(), Came::Message(ping()));
    let waiting = waits(channel, None);
    clock.step(WRITE_TIMEOUT * 2);
    device.tell(Tell::Say);
    let (came, channel) = waiting.join().unwrap();
    assert_eq!(came.unwrap(), Came::Message(ping()), "still connected");
    drop(channel);
    device.end();
}

/// Let go of, a channel ends its connection, which the device sees end:
/// closed, or reset for what was left unread.
#[test]
fn a_channel_let_go_of_ends_its_connection() {
    let (address, device) = echoing();
    let (outgoing, channel, _) =
        Channel::connect_with_clock(&[address], &stepped()).expect("a connection");
    drop(channel);
    let _ended = device.join().unwrap();
    assert!(outgoing.send(&ping()).is_err());
    // No harm in closing what's gone.
    outgoing.close();
}

/// Closed, by its own end or by the other end of its sends, what was given
/// before goes first, and then a goodbye.
#[test]
fn a_channel_closed_sends_what_it_was_given_first() {
    for by_itself in [true, false] {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        let address = listener.local_addr().expect("its address");
        let device = thread::spawn(move || {
            let (tcp, _) = listener.accept().expect("the sender");
            let tls = ServerConnection::new(server_config()).expect("TLS");
            let (_outgoing, mut channel) =
                Channel::start(tcp, tls.into(), &Clock::system()).expect("the handshake");
            [next(&mut channel), next(&mut channel), next(&mut channel)]
        });
        let (outgoing, mut channel, _) =
            Channel::connect_with_clock(&[address], &stepped()).expect("a connection");
        outgoing.send(&ping()).unwrap();
        outgoing.send(&ping()).unwrap();
        if by_itself {
            channel.close();
        } else {
            outgoing.close();
            assert_eq!(next(&mut channel), Ok(Came::Closed));
            assert_eq!(next(&mut channel), Ok(Came::Closed), "and stays so");
            let now = channel.clock().now();
            assert!(!channel.pause(now).unwrap());
            channel.close();
        }
        let heard = device.join().unwrap();
        let sent = Ok(Came::Message(ping()));
        assert_eq!(heard, [sent.clone(), sent, Ok(Came::Closed)], "{by_itself}");
    }
}

/// Paused, it sends what it's given and reads nothing: what the device says
/// meanwhile is there after.
#[test]
fn a_channel_paused_sends_and_reads_nothing() {
    let (address, device) = echoing();
    let clock = stepped();
    let (outgoing, mut channel, _) =
        Channel::connect_with_clock(&[address], &clock).expect("a connection");
    outgoing.send(&ping()).unwrap();
    // For no time at all, and till it's nudged.
    assert!(channel.pause(clock.now()).unwrap());
    outgoing.nudge();
    assert!(channel.pause(clock.now() + WRITE_TIMEOUT).unwrap());
    assert_eq!(channel.plain, b"");
    assert_eq!(next(&mut channel), Ok(Came::Message(ping())));
    channel.close();
    assert_eq!(device.join().unwrap(), Ok(()));
}

/// A device's channel to a sender that shakes hands and, in the same write
/// as the end of its side of the handshake, sends a message, and its
/// goodbye if `goodbye`; then nothing more, the connection kept open till
/// the test has the sender's end back.
fn told_with_the_end_of_the_handshake(goodbye: bool) -> (Channel, thread::JoinHandle<TcpStream>) {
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
    let (_, channel) = Channel::start(tcp, tls.into(), &stepped()).expect("the handshake");
    (channel, sender)
}

/// A message that comes in the same read as the end of the handshake,
/// which TLS takes in as it shakes hands, is read, though nothing more
/// comes after it: as a sender's first, sent at once, may.
#[test]
fn what_comes_with_the_end_of_the_handshake_is_read() {
    let (mut channel, sender) = told_with_the_end_of_the_handshake(false);
    assert_eq!(next(&mut channel), Ok(Came::Message(ping())));
    let _tcp = sender.join().unwrap();
}

/// A goodbye that comes with the end of the handshake, after a message,
/// ends the reading half once the message is read, though the connection
/// is still open.
#[test]
fn a_goodbye_with_the_end_of_the_handshake_ends_the_reading_after_it() {
    let (mut channel, sender) = told_with_the_end_of_the_handshake(true);
    assert_eq!(next(&mut channel), Ok(Came::Message(ping())));
    assert_eq!(next(&mut channel), Ok(Came::Closed));
    let _tcp = sender.join().unwrap();
}

/// What the device says is read while a send waits for it to take more.
/// With many more sends waiting, it's listened to no more till it takes
/// them, so what it says, each to be answered, never piles up.
#[test]
fn what_a_device_says_is_read_while_a_send_waits_for_it_to_take_more() {
    let device = Slow::start();
    let clock = stepped();
    let (outgoing, mut channel, _) =
        Channel::connect_with_clock(&[device.address], &clock).expect("a connection");
    outgoing.send_frame(vec![0; MUCH]).unwrap();
    device.tell(Tell::Say);
    assert_eq!(next(&mut channel), Ok(Came::Message(ping())));

    for _ in 0..MAX_UNSENT {
        outgoing.send(&ping()).unwrap();
    }
    device.tell(Tell::Say);
    let until = clock.now() + WRITE_TIMEOUT / 2;
    let waiting = waits(channel, Some(until));
    clock.until_waiting(1);
    clock.step(WRITE_TIMEOUT / 2);
    let (came, mut channel) = waiting.join().unwrap();
    assert_eq!(came.unwrap(), Came::Late, "it isn't listened to");
    let taking = thread::spawn(move || {
        device.tell(Tell::Take);
        device
    });
    assert_eq!(next(&mut channel), Ok(Came::Message(ping())));
    drop(channel);
    taking.join().unwrap().end();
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

/// A device that shakes hands in time, if slowly, is connected to, and what
/// it says is then waited for as long as it takes.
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
        // Kept till the test is over, but for a word.
        let _ = going.recv();
        let mut stream = rustls::Stream::new(&mut tls, &mut tcp);
        stream.write_all(&ping().frame()).expect("the message");
        let _ = going.recv();
    });
    let connecting = {
        let clock = clock.clone();
        thread::spawn(move || Channel::connect_with_clock(&[address], &clock))
    };
    clock.step(HANDSHAKE_TIMEOUT * 3 / 5);
    go.send(()).expect("the device");
    let (_outgoing, channel, _) = connecting.join().unwrap().expect("in time, if slowly");
    let waiting = waits(channel, None);
    clock.step(HANDSHAKE_TIMEOUT * 10);
    go.send(()).expect("the device");
    assert_eq!(waiting.join().unwrap().0.unwrap(), Came::Message(ping()));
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
        let (_, _channel, shown) =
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
    let (outgoing, mut channel, _) =
        Channel::connect_with_clock(&[address], &clock).expect("a connection");
    let text = |text: &str| CastMessage::json("sender-0", PLATFORM, HEARTBEAT, &json!(text));
    let within = Duration::from_secs(5);
    outgoing.send(&ping()).unwrap();
    outgoing.send(&text("this")).unwrap();
    let found = channel.within(within, |it| *it == text("this"));
    assert_eq!(found.unwrap(), Came::Message(text("this")));

    let waiting = {
        thread::spawn(move || {
            let found = channel.within(within, |it| *it == text("that"));
            (found, channel)
        })
    };
    clock.until_waiting(1);
    clock.step(within);
    let (found, mut channel) = waiting.join().unwrap();
    assert_eq!(found.unwrap(), Came::Late);
    outgoing.send(&text("that")).unwrap();
    assert_eq!(next(&mut channel), Ok(Came::Message(text("that"))));
    outgoing.close();
    let closed = channel.within(within, |_| true);
    assert_eq!(closed.unwrap(), Came::Closed);
    let _ = device.join().unwrap();
}
