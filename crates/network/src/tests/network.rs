use std::io::Read;
use std::net::{Ipv4Addr, TcpListener};
use std::os::fd::OwnedFd;
use std::process::Command;
use std::time::Instant;

use super::*;

const WAIT: Duration = Duration::from_secs(2);

/// Held while a test starts a process, and while `refusing` listens: on
/// macOS a socket is made, then kept from processes started after, so one
/// started between the two would have the listener, and listen on.
static STARTING: Mutex<()> = Mutex::new(());

/// An address that refuses connections while the connection given with
/// it is held: a port the system picked, listened on only to connect to
/// it once. The connection keeps the port from being given to anything
/// else, and nothing listens on it after. (A port bound but not listening
/// isn't refused on macOS: what's sent to it is dropped.)
fn refusing() -> ((TcpStream, TcpStream), SocketAddr) {
    let _starting = lock(&STARTING);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let client = TcpStream::connect(address).unwrap();
    let (server, _) = listener.accept().unwrap();
    ((client, server), address)
}

#[test]
fn connects_at_the_first_address_that_takes_it() {
    let (_held, refused) = refusing();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let open = listener.local_addr().unwrap();
    let (stream, address) = connect_first(&[refused, open], WAIT).unwrap();
    assert_eq!(address, open);
    assert_eq!(stream.peer_addr().unwrap(), open);
    assert_eq!(connect_first(&[open, refused], WAIT).unwrap().1, open);
}

#[test]
fn with_none_taking_it_the_last_refusal_is_the_error() {
    let (_held, refused) = refusing();
    let err = connect_first(&[refused], WAIT).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::ConnectionRefused);
    let err = connect_first(&[], WAIT).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::NotFound);
}

/// What comes of trying an address, in a test of `connect_first_with_clock`.
#[derive(Clone, Copy)]
enum Answer {
    /// It refuses, after so long.
    Refuses(Duration),
    /// It takes nothing, till the timeout.
    Silent,
    /// It takes it.
    Takes,
}

/// Addresses tried with `connect_first_with_clock`, each answering as the one
/// in its place in `answers`, on a clock stepped as long as each takes: the
/// places tried, in order, from 1; the place connected to; and how long it all
/// took.
fn try_all(answers: &[Answer], timeout: Duration) -> (Vec<u16>, io::Result<u16>, Duration) {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let addresses: Vec<SocketAddr> = (1..=answers.len())
        .map(|place| (Ipv4Addr::LOCALHOST, place as u16).into())
        .collect();
    let mut tried = Vec::new();
    let connected = connect_first_with_clock(&addresses, timeout, &clock, |address, timeout| {
        let place = address.port();
        tried.push(place);
        match answers[usize::from(place) - 1] {
            Answer::Refuses(after) => {
                clock.step(after);
                Err(io::ErrorKind::ConnectionRefused.into())
            }
            Answer::Silent => {
                clock.step(timeout);
                Err(io::ErrorKind::TimedOut.into())
            }
            Answer::Takes => Ok(place),
        }
    });
    let connected = connected.map(|(place, address)| {
        assert_eq!(address.port(), place, "the address it was");
        place
    });
    (tried, connected, clock.now() - start)
}

/// However many addresses take nothing, they're tried for three timeouts
/// in all, not one each.
#[test]
fn addresses_taking_nothing_are_tried_for_three_timeouts_in_all() {
    let timeout = Duration::from_millis(200);
    let (tried, connected, took) = try_all(&[Answer::Silent; 20], timeout);
    assert_eq!(tried, [1, 2, 3]);
    assert_eq!(connected.unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert_eq!(took, timeout * TRIED_FOR);
}

/// An address is tried till the three timeouts are over, and holds it up
/// a timeout more at most; none is once they're over.
#[test]
fn an_address_is_tried_till_three_timeouts_are_over_and_not_after() {
    let timeout = Duration::from_millis(200);
    let over = timeout * TRIED_FOR;
    let before = over - Duration::from_millis(1);
    let answers = [Answer::Refuses(before), Answer::Silent, Answer::Takes];
    let (tried, connected, took) = try_all(&answers, timeout);
    assert_eq!(tried, [1, 2], "the second started in time");
    assert_eq!(connected.unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert_eq!(took, before + timeout, "a timeout more");
    let (tried, connected, _) = try_all(&[Answer::Refuses(over), Answer::Takes], timeout);
    assert_eq!(tried, [1], "none started once they're over");
    assert_eq!(
        connected.unwrap_err().kind(),
        io::ErrorKind::ConnectionRefused
    );
}

/// Addresses refusing at once take none of the time, and one taking
/// nothing only its own, so an address after them that takes it is still
/// tried.
#[test]
fn an_address_after_those_refusing_or_taking_nothing_is_still_tried() {
    let timeout = Duration::from_millis(200);
    let mut answers = vec![Answer::Refuses(Duration::ZERO); 50];
    answers.extend([Answer::Silent, Answer::Takes]);
    let (tried, connected, took) = try_all(&answers, timeout);
    assert_eq!(tried, (1..=52).collect::<Vec<_>>());
    assert_eq!(connected.unwrap(), 52);
    assert_eq!(took, timeout);
}

#[test]
fn a_lock_a_panic_left_poisoned_still_locks() {
    let mutex = Mutex::new(1);
    let _ = std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let _held = mutex.lock().unwrap();
                panic!("while holding it");
            })
            .join()
    });
    assert!(mutex.is_poisoned());
    *lock(&mutex) += 1;
    assert_eq!(*lock(&mutex), 2);
}

#[test]
fn a_connection_taken_and_let_go_of_closes_though_another_process_has_it() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut device = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let taken = Accepted::from(listener.accept().unwrap().0);
    // As a process started as it was taken would: with it too, for longer
    // than the test runs.
    let mut holding = {
        let _starting = lock(&STARTING);
        Command::new("sleep")
            .arg("3600")
            .stdin(OwnedFd::from(taken.try_clone().unwrap()))
            .spawn()
            .unwrap()
    };
    drop(taken);
    // Left open, the read waits on with it.
    let read = device.read(&mut [0; 1]);
    holding.kill().ok();
    holding.wait().ok();
    assert_eq!(read.ok(), Some(0), "the device sees it closed");
}

#[test]
fn a_name_is_shown_without_control_characters_or_what_turns_text_around() {
    assert_eq!(shown_name(" Living\0 Room\u{7}\n "), "Living Room");
    assert_eq!(shown_name("\u{202e}VT moor gniviL"), "VT moor gniviL");
    assert_eq!(shown_name("\u{2067}Kitchen\u{2069}\u{85}"), "Kitchen");
    assert_eq!(
        shown_name("Café 👨\u{200d}👩\u{200d}👧"),
        "Café 👨\u{200d}👩\u{200d}👧",
        "a joiner isn't one"
    );
    assert_eq!(shown_name("\0\u{1b}"), "");
}

/// One claiming another's id is kept apart from it, as the id at its
/// address, each address its own.
#[test]
fn a_device_claiming_anothers_id_is_kept_as_the_id_at_its_address() {
    let v4: IpAddr = "192.0.2.7".parse().unwrap();
    let v6: IpAddr = "2001:db8::7".parse().unwrap();
    assert_eq!(claimed("uuid:tv", v4), "uuid:tv at 192.0.2.7");
    assert_eq!(claimed("uuid:tv", v6), "uuid:tv at 2001:db8::7");
    assert_ne!(claimed("uuid:tv", v4), claimed("uuid:radio", v4));
    assert_ne!(claimed("uuid:tv", v4), "uuid:tv", "not the id itself");
}
