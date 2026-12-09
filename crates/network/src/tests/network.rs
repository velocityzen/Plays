use std::io::Read;
use std::net::{Ipv4Addr, TcpListener};
use std::os::fd::OwnedFd;
use std::process::Command;
use std::time::Instant;

use socket2::{Domain, Socket, Type};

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

/// An address that neither takes a connection nor refuses one while what's
/// given with it is held, as a host that's gone: connecting to it waits
/// till it times out. On macOS, a port bound but not listened on, what's
/// sent to which is dropped; elsewhere, where that's refused, one listened
/// on whose queue of connections not yet taken is full, those in it held.
fn taking_nothing() -> ((Socket, Vec<TcpStream>), SocketAddr) {
    let _starting = lock(&STARTING);
    let socket = Socket::new(Domain::IPV4, Type::STREAM, None).unwrap();
    socket
        .bind(&SocketAddr::from((Ipv4Addr::LOCALHOST, 0)).into())
        .unwrap();
    let address = socket.local_addr().unwrap().as_socket().unwrap();
    let mut queued = Vec::new();
    if cfg!(not(target_os = "macos")) {
        socket.listen(0).unwrap();
        while let Ok(stream) = TcpStream::connect_timeout(&address, Duration::from_millis(200)) {
            queued.push(stream);
            assert!(queued.len() < 64, "the queue never filled");
        }
    }
    ((socket, queued), address)
}

/// However many addresses take nothing, they're tried for three timeouts
/// in all, not one each, and one more at most.
#[test]
fn addresses_taking_nothing_are_tried_for_three_timeouts_in_all() {
    let (_held, silent) = taking_nothing();
    let timeout = Duration::from_millis(200);
    let start = Instant::now();
    let err = connect_first(&[silent; 20], timeout).unwrap_err();
    let took = start.elapsed();
    assert_eq!(err.kind(), io::ErrorKind::TimedOut);
    assert!(
        took >= timeout * TRIED_FOR && took < timeout * (TRIED_FOR + 2),
        "{took:?}"
    );
}

/// Addresses refusing at once take next to none of the time, and one
/// taking nothing only its own, so an address after them that takes it is
/// still tried.
#[test]
fn an_address_after_those_refusing_or_taking_nothing_is_still_tried() {
    let (_held, refused) = refusing();
    let (_also_held, silent) = taking_nothing();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let open = listener.local_addr().unwrap();
    let mut addresses = vec![refused; 50];
    addresses.extend([silent, open]);
    let (_, address) = connect_first(&addresses, Duration::from_millis(200)).unwrap();
    assert_eq!(address, open);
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
    // As a process started as it was taken would: with it too.
    let mut holding = {
        let _starting = lock(&STARTING);
        Command::new("sleep")
            .arg("30")
            .stdin(OwnedFd::from(taken.try_clone().unwrap()))
            .spawn()
            .unwrap()
    };
    drop(taken);
    device.set_read_timeout(Some(WAIT)).unwrap();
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
