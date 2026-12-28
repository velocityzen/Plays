//! Plays: a picture that other programs ask for before it's ready, or after.

use std::io::{ErrorKind, Read as _};
use std::os::fd::{FromRawFd as _, IntoRawFd as _};
use std::time::Duration;

use calloop::EventLoop;
use filedescriptor::{FileDescriptor, Pipe};

use super::*;

/// The end that another program gives to write to, and the end that it reads,
/// which doesn't wait.
fn pipe() -> (OwnedFd, FileDescriptor) {
    let Pipe { mut read, write } = Pipe::new().unwrap();
    read.set_non_blocking(true).unwrap();
    // SAFETY: `into_raw_fd` gives the descriptor away.
    (unsafe { OwnedFd::from_raw_fd(write.into_raw_fd()) }, read)
}

/// All that comes down `pipe` until it's closed.
fn all(event_loop: &mut EventLoop<'_, ()>, mut pipe: FileDescriptor) -> Vec<u8> {
    let mut got = Vec::new();
    let mut part = [0; 10_000];
    loop {
        match pipe.read(&mut part) {
            Ok(0) => return got,
            Ok(size) => got.extend_from_slice(&part[..size]),
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                event_loop.dispatch(Duration::ZERO, &mut ()).unwrap();
            }
            Err(err) => panic!("{err}"),
        }
    }
}

#[test]
fn each_program_gets_it_whenever_it_asks() {
    let mut event_loop = EventLoop::<()>::try_new().unwrap();
    let handle = event_loop.handle();
    let bytes: Vec<u8> = (0..300_000).map(|at| (at / 7) as u8).collect();
    let promised = Promised::new();
    let (early, mut early_read) = pipe();
    let (second, second_read) = pipe();
    promised.send(&handle, early);
    promised.send(&handle, second);
    event_loop.dispatch(Duration::ZERO, &mut ()).unwrap();
    let nothing_yet = early_read.read(&mut [0; 10]).unwrap_err();
    assert_eq!(nothing_yet.kind(), ErrorKind::WouldBlock, "it waits");

    promised.keep(&handle, bytes.clone());
    assert!(!promised.break_off(), "it's there");
    let (late, late_read) = pipe();
    promised.send(&handle, late);
    for read in [early_read, second_read, late_read] {
        assert!(all(&mut event_loop, read) == bytes);
    }
}

/// A program that waits for a picture that never comes would wait forever if
/// its pipe stayed open.
#[test]
fn a_program_gets_nothing_once_it_never_comes() {
    let mut event_loop = EventLoop::<()>::try_new().unwrap();
    let handle = event_loop.handle();
    let promised = Promised::new();
    let (early, early_read) = pipe();
    promised.send(&handle, early);
    assert!(promised.break_off());
    let (late, late_read) = pipe();
    promised.send(&handle, late);
    for read in [early_read, late_read] {
        assert!(all(&mut event_loop, read).is_empty());
    }
}
