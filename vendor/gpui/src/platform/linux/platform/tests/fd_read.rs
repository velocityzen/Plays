//! Plays: reads of a pipe from another program, that give up once nothing
//! has come for a while.

use std::io::{ErrorKind, Write as _};

use filedescriptor::Pipe;

use super::*;

/// Longer than any test waits for what it sends: a read that waits this
/// long has missed it.
const LONG: Duration = Duration::from_secs(60);

/// The error a read that gave up gives, as an I/O error's kind.
fn gave_up(read: FdRead) -> ErrorKind {
    read.sent()
        .unwrap_err()
        .downcast::<std::io::Error>()
        .unwrap()
        .kind()
}

#[test]
fn a_read_takes_what_was_sent_before_the_other_end_closed() {
    let mut pipe = Pipe::new().unwrap();
    pipe.write.write_all(b"clipboard").unwrap();
    drop(pipe.write);
    assert_eq!(super::super::read_fd(pipe.read).unwrap(), b"clipboard");
}

/// What comes in parts is read till the other end closes, however long
/// the parts take, each within the wait.
#[test]
fn a_read_takes_what_comes_in_parts_till_the_other_end_closes() {
    let pipe = Pipe::new().unwrap();
    let mut write = pipe.write;
    let writer = std::thread::spawn(move || {
        for part in [b"one ", b"two ", b"six "] {
            write.write_all(part).unwrap();
        }
    });
    let read = read_fd_waiting(pipe.read, LONG).unwrap().sent().unwrap();
    writer.join().unwrap();
    assert_eq!(read, b"one two six ");
}

/// A read of an end that sends nothing, nor closes, gives up once the wait
/// is over: here at once, as there is none. Its error says it timed out.
#[test]
fn a_read_gives_up_on_an_end_that_sends_nothing() {
    let pipe = Pipe::new().unwrap();
    let read = read_fd_waiting(pipe.read, Duration::ZERO).unwrap();
    assert!(matches!(&read, FdRead::Waiting(_, read) if read.is_empty()));
    assert_eq!(gave_up(read), ErrorKind::TimedOut);
    drop(pipe.write);
}

/// A read that gave up keeps what came before, and reads on from its pipe,
/// which says it's still open till the other end closes it.
#[test]
fn a_read_that_gave_up_reads_on_from_its_pipe() {
    let mut pipe = Pipe::new().unwrap();
    pipe.write.write_all(b"early ").unwrap();
    let FdRead::Waiting(mut fd, mut read) = read_fd_waiting(pipe.read, Duration::ZERO).unwrap()
    else {
        panic!("read to the end of a pipe still open");
    };
    assert_eq!(read, b"early ");
    assert!(!read_ready(&mut fd, &mut read).unwrap(), "still open");
    assert_eq!(read, b"early ");
    pipe.write.write_all(b"late").unwrap();
    assert!(!read_ready(&mut fd, &mut read).unwrap(), "still open");
    assert_eq!(read, b"early late");
    drop(pipe.write);
    assert!(read_ready(&mut fd, &mut read).unwrap(), "closed");
    assert_eq!(read, b"early late");
}

/// More than one part holds is read whole.
#[test]
fn a_read_takes_more_than_one_part_holds() {
    let pipe = Pipe::new().unwrap();
    let mut write = pipe.write;
    let sent: Vec<u8> = (0..100_000u32).map(|at| at as u8).collect();
    let writer = std::thread::spawn({
        let sent = sent.clone();
        move || write.write_all(&sent).unwrap()
    });
    let read = read_fd_waiting(pipe.read, LONG).unwrap().sent().unwrap();
    writer.join().unwrap();
    assert_eq!(read, sent);
}

/// An error other than one to wait out is passed on.
#[test]
fn a_read_passes_on_an_error_other_than_one_to_wait_out() {
    let pipe = Pipe::new().unwrap();
    let mut write = pipe.write;
    let mut read = Vec::new();
    // Reading the end that only writes.
    assert!(read_ready(&mut write, &mut read).is_err());
    let read_end = pipe.read;
    assert!(read_fd_waiting(write, Duration::ZERO).is_err());
    drop(read_end);
}

/// A read from another program waits 2 seconds for more, where one that
/// never sent hung the app.
#[test]
fn a_read_from_another_program_waits_two_seconds_for_more() {
    assert_eq!(READ_FD_WAIT, Duration::from_secs(2));
}
