use std::net::{Ipv4Addr, TcpListener};
use std::thread;

use super::*;

/// A connection, what its thread waits in by `clock`, and the other side of
/// it.
fn connected(clock: &Clock) -> (Poller, Connection, TcpStream) {
    let poller = Poller::new(clock).unwrap();
    let (ours, theirs) = another(&poller);
    (poller, ours, theirs)
}

/// A connection that `poller` watches, and the other side of it.
fn another(poller: &Poller) -> (Connection, TcpStream) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let ours = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (theirs, _) = listener.accept().unwrap();
    (poller.watch(ours).unwrap(), theirs)
}

/// What's read of `connection`, waiting for it for as long as it takes.
fn read(poller: &mut Poller, connection: &mut Connection, buffer: &mut [u8]) -> io::Result<usize> {
    loop {
        match connection.read(buffer) {
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => poller.wait(None)?,
            read => return read,
        }
    }
}

/// `poller` waiting on a thread of its own till `done`.
fn waiting(
    mut poller: Poller,
    until: Option<Instant>,
    mut done: impl FnMut() -> bool + Send + 'static,
) -> thread::JoinHandle<Poller> {
    thread::spawn(move || {
        while !done() {
            poller.wait(until).unwrap();
        }
        poller
    })
}

#[test]
fn what_the_other_side_sends_ends_a_wait() {
    let (mut poller, mut ours, mut theirs) = connected(&Clock::system());
    let mut buffer = [0; 8];
    let none = ours.read(&mut buffer).unwrap_err();
    assert_eq!(none.kind(), io::ErrorKind::WouldBlock, "a read never waits");
    let sending = thread::spawn(move || {
        theirs.write_all(b"news").unwrap();
        theirs
    });
    assert_eq!(read(&mut poller, &mut ours, &mut buffer).unwrap(), 4);
    assert_eq!(&buffer[..4], b"news");
    drop(sending.join().unwrap());
    let closed = read(&mut poller, &mut ours, &mut buffer).unwrap();
    assert_eq!(closed, 0, "it closed");
}

/// Full, a write says so rather than wait, and a wait ends as there's room
/// again.
#[test]
fn the_other_side_taking_more_ends_a_wait() {
    let (mut poller, mut ours, mut theirs) = connected(&Clock::system());
    let mut sent = 0;
    loop {
        match ours.write(&[7; 64 * 1024]) {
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
    while let Err(err) = ours.write(&[8]) {
        assert_eq!(err.kind(), io::ErrorKind::WouldBlock);
        poller.wait(None).unwrap();
    }
    let mut theirs = taking.join().unwrap();
    let mut last = [0];
    theirs.read_exact(&mut last).unwrap();
    assert_eq!(last, [8]);
}

/// An order ends a wait, be it given before the wait or during it, from any
/// thread. So does a nudge, which gives none.
#[test]
fn an_order_ends_a_wait() {
    let mut poller = Poller::new(&Clock::system()).unwrap();
    let (orders, taken) = poller.orders();
    orders.give("first").unwrap();
    poller.wait(None).unwrap();
    assert_eq!(taken.try_recv(), Ok("first"));
    orders.nudge();
    poller.wait(None).unwrap();
    assert!(taken.try_recv().is_err());
    let another = orders.clone();
    let done = waiting(poller, None, move || taken.try_recv() == Ok("second"));
    another.give("second").unwrap();
    drop(done.join().unwrap());
    // Its thread gone, nobody takes one, and a nudge does no harm.
    let gone = orders.give("third").unwrap_err();
    assert_eq!(gone.kind(), io::ErrorKind::NotConnected);
    orders.nudge();
}

/// One connection gone, the same thread waits for the next one, and for the
/// orders it's given meanwhile.
#[test]
fn it_waits_for_another_connection_after_the_first() {
    let (mut poller, first, theirs) = connected(&Clock::system());
    let (orders, taken) = poller.orders();
    drop((first, theirs));
    orders.give(1).unwrap();
    let (mut second, mut theirs) = another(&poller);
    theirs.write_all(b"news").unwrap();
    let mut buffer = [0; 8];
    assert_eq!(read(&mut poller, &mut second, &mut buffer).unwrap(), 4);
    assert_eq!(taken.try_recv(), Ok(1));
}

/// A wait ends once the clock a test steps shows the time, and no sooner.
#[test]
fn a_wait_ends_at_its_time() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let poller = Poller::new(&clock).unwrap();
    let until = start + Duration::from_secs(5);
    let at = clock.clone();
    let done = waiting(poller, Some(until), move || at.now() >= until);
    clock.until_waiting(1);
    clock.step(Duration::from_secs(4));
    clock.until_waiting(1);
    assert!(!done.is_finished(), "a second is left");
    clock.step(Duration::from_secs(1));
    let mut poller = done.join().unwrap();
    assert_eq!(clock.waiting(), 0);
    // For a time already past, not at all.
    poller.wait(Some(start)).unwrap();
}

/// What ends a wait before its time has the thread no longer count among
/// those that wait on the clock.
#[test]
fn a_wait_ended_by_something_else_is_off_the_clock() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let poller = Poller::new(&clock).unwrap();
    let (orders, taken) = poller.orders();
    let until = start + Duration::from_secs(5);
    let done = waiting(poller, Some(until), move || taken.try_recv().is_ok());
    clock.until_waiting(1);
    orders.give(()).unwrap();
    let poller = done.join().unwrap();
    assert_eq!(clock.waiting(), 0);
    drop(poller);
    // Gone, it's no longer woken.
    clock.step(Duration::from_secs(10));
}

#[test]
fn let_go_of_it_closes_the_connection() {
    let (_poller, ours, mut theirs) = connected(&Clock::system());
    drop(ours);
    assert_eq!(theirs.read(&mut [0; 8]).unwrap(), 0);
}

/// Takes as many bytes as it has room for, and has more wait.
#[derive(Default)]
struct Narrow {
    room: usize,
    taken: Vec<u8>,
}

impl Write for Narrow {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.room == 0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let n = buf.len().min(self.room);
        self.room -= n;
        self.taken.extend(&buf[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// However little of them the other side takes at a time.
#[test]
fn messages_are_sent_whole_and_in_order() {
    let now = Instant::now();
    let mut outbox = Outbox::new(Duration::from_secs(1));
    for message in ["one ", "", "two ", "three"] {
        outbox.push(message.into());
    }
    assert_eq!(outbox.len(), 3, "an empty one is none");
    assert_eq!(outbox.deadline(), None, "none was tried");
    let mut other = Narrow::default();
    for left in [3, 2, 1, 1, 0] {
        other.room = 3;
        outbox.flush(&mut other, now).unwrap();
        assert_eq!(outbox.len(), left);
    }
    assert_eq!(other.taken, b"one two three");
    assert_eq!((outbox.is_empty(), outbox.deadline()), (true, None));
}

/// The other side has the same time for each message, from when it could
/// first have had some of it.
#[test]
fn a_message_that_isnt_taken_whole_in_time_is_an_error() {
    let (start, within) = (Instant::now(), Duration::from_secs(10));
    let last = start + within - Duration::from_millis(1);
    let mut other = Narrow::default();
    let mut outbox = Outbox::new(within);
    outbox.push(b"first".to_vec());
    outbox.push(b"second".to_vec());
    outbox.flush(&mut other, start).unwrap();
    assert_eq!(outbox.deadline(), Some(start + within));
    other.room = 5 + 1;
    outbox.flush(&mut other, last).unwrap();
    assert_eq!(other.taken, b"firsts");
    assert_eq!(outbox.deadline(), Some(last + within), "the second's own");
    outbox.flush(&mut other, start + within).unwrap();
    let late = outbox.flush(&mut other, last + within).unwrap_err();
    assert_eq!(late.kind(), io::ErrorKind::TimedOut);
}

#[test]
fn nothing_is_sent_over_a_connection_thats_closed() {
    let (_poller, mut ours, _theirs) = connected(&Clock::system());
    ours.shutdown().unwrap();
    let mut outbox = Outbox::new(Duration::from_secs(1));
    outbox.push(b"late".to_vec());
    let closed = outbox.flush(&mut ours, Instant::now()).unwrap_err();
    assert_ne!(closed.kind(), io::ErrorKind::TimedOut);
}
