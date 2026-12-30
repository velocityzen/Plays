use std::net::{Ipv4Addr, TcpListener};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use super::*;

/// A connection, its waits by `clock`, and the other side of it.
fn connected(clock: &Clock) -> (Duplex, TcpStream) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let ours = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (theirs, _) = listener.accept().unwrap();
    (Duplex::new(ours, clock).unwrap(), theirs)
}

/// What's read of `duplex`, waiting for it for as long as it takes.
fn read(duplex: &mut Duplex, buffer: &mut [u8]) -> io::Result<usize> {
    loop {
        match duplex.read(buffer) {
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => duplex.wait(None)?,
            read => return read,
        }
    }
}

/// `duplex` waiting on a thread of its own till `done` of it, once it waits
/// on `clock`.
fn waiting(
    mut duplex: Duplex,
    until: Option<Instant>,
    mut done: impl FnMut(&mut Duplex) -> bool + Send + 'static,
) -> thread::JoinHandle<Duplex> {
    thread::spawn(move || {
        while !done(&mut duplex) {
            duplex.wait(until).unwrap();
        }
        duplex
    })
}

#[test]
fn what_the_other_side_sends_ends_a_wait() {
    let (mut duplex, mut theirs) = connected(&Clock::system());
    let mut buffer = [0; 8];
    let none = duplex.read(&mut buffer).unwrap_err();
    assert_eq!(none.kind(), io::ErrorKind::WouldBlock, "a read never waits");
    let sending = thread::spawn(move || {
        theirs.write_all(b"news").unwrap();
        theirs
    });
    assert_eq!(read(&mut duplex, &mut buffer).unwrap(), 4);
    assert_eq!(&buffer[..4], b"news");
    drop(sending.join().unwrap());
    assert_eq!(read(&mut duplex, &mut buffer).unwrap(), 0, "it closed");
}

/// Full, a write says so rather than wait, and a wait ends as there's room
/// again.
#[test]
fn the_other_side_taking_more_ends_a_wait() {
    let (mut duplex, mut theirs) = connected(&Clock::system());
    let mut sent = 0;
    loop {
        match duplex.write(&[7; 64 * 1024]) {
            Ok(n) => sent += n,
            Err(err) => {
                assert_eq!(err.kind(), io::ErrorKind::WouldBlock);
                break;
            }
        }
    }
    let taking = thread::spawn(move || {
        let mut taken = vec![0; sent];
        theirs.read_exact(&mut taken).unwrap();
        theirs
    });
    while let Err(err) = duplex.write(&[8]) {
        assert_eq!(err.kind(), io::ErrorKind::WouldBlock);
        duplex.wait(None).unwrap();
    }
    let mut theirs = taking.join().unwrap();
    let mut last = [0];
    theirs.read_exact(&mut last).unwrap();
    assert_eq!(last, [8]);
}

/// Its bell ends a wait, be it rung before the wait or during it, from any
/// thread.
#[test]
fn its_bell_ends_a_wait() {
    let (mut duplex, _theirs) = connected(&Clock::system());
    // Writable, which it says once.
    duplex.wait(None).unwrap();
    let bell = duplex.bell();
    bell.ring();
    duplex.wait(None).unwrap();
    let (given, take) = mpsc::channel();
    let done = waiting(duplex, None, move |_| take.try_recv().is_ok());
    given.send(()).unwrap();
    bell.ring();
    done.join().unwrap();
    // Its connection gone, there's none to wake, and no harm in it.
    bell.ring();
}

/// A wait ends once the clock a test steps shows the time, and no sooner.
#[test]
fn a_wait_ends_at_its_time() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let (duplex, _theirs) = connected(&clock);
    let until = start + Duration::from_secs(5);
    let at = clock.clone();
    let done = waiting(duplex, Some(until), move |_| at.now() >= until);
    clock.until_waiting(1);
    clock.step(Duration::from_secs(4));
    clock.until_waiting(1);
    assert!(!done.is_finished(), "a second is left");
    clock.step(Duration::from_secs(1));
    let mut duplex = done.join().unwrap();
    assert_eq!(clock.waiting(), 0);
    // For a time already past, not at all.
    duplex.wait(Some(start)).unwrap();
}

/// What ends a wait before its time has the thread no longer count among
/// those that wait on the clock.
#[test]
fn a_wait_ended_by_something_else_is_off_the_clock() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let (duplex, _theirs) = connected(&clock);
    let bell = duplex.bell();
    let (given, take) = mpsc::channel();
    let until = start + Duration::from_secs(5);
    let done = waiting(duplex, Some(until), move |_| take.try_recv().is_ok());
    clock.until_waiting(1);
    given.send(()).unwrap();
    bell.ring();
    let duplex = done.join().unwrap();
    assert_eq!(clock.waiting(), 0);
    drop(duplex);
    // Gone, it's no longer woken.
    clock.step(Duration::from_secs(10));
}

#[test]
fn let_go_of_it_closes_the_connection() {
    let (duplex, mut theirs) = connected(&Clock::system());
    drop(duplex);
    assert_eq!(theirs.read(&mut [0; 8]).unwrap(), 0);
}
