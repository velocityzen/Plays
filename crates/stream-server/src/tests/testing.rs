use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::process::Stdio;
use std::thread;

use super::{ffmpeg, nothing_listens_at};

type Flags = libc::tcflag_t;

/// A terminal of the test's own: its controller, and the end a program
/// reads as its terminal.
fn terminal() -> (OwnedFd, OwnedFd) {
    let (mut controller, mut end) = (0, 0);
    // SAFETY: the two descriptors are written to the ints given; no name,
    // modes or size are asked for or given.
    let opened = unsafe {
        libc::openpty(
            &mut controller,
            &mut end,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(opened, 0, "{}", io::Error::last_os_error());
    // SAFETY: openpty opened both, and nothing else owns them.
    unsafe { (OwnedFd::from_raw_fd(controller), OwnedFd::from_raw_fd(end)) }
}

/// How `terminal` takes what's typed and shows it: its flags and its
/// control characters.
fn modes(terminal: &OwnedFd) -> (Flags, Flags, Flags, Flags, Vec<libc::cc_t>) {
    // SAFETY: termios is integers alone, for which zero is a value.
    let mut modes: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: the descriptor is open while `terminal` is, and the modes are
    // written to the termios given.
    let read = unsafe { libc::tcgetattr(terminal.as_raw_fd(), &mut modes) };
    assert_eq!(read, 0, "{}", io::Error::last_os_error());
    (
        modes.c_iflag,
        modes.c_oflag,
        modes.c_cflag,
        modes.c_lflag,
        modes.c_cc.to_vec(),
    )
}

/// Several at once, as tests run them, given the terminal, leave it as it
/// was: without `-nostdin` they leave it raw nearly every time.
#[test]
fn ffmpeg_leaves_the_terminal_as_it_was() {
    let (_controller, terminal) = terminal();
    let before = modes(&terminal);
    let runs: Vec<_> = (0..8)
        .map(|_| {
            ffmpeg()
                .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i"])
                .arg("testsrc=size=160x120:rate=25:duration=1")
                .args(["-f", "null", "-"])
                .stdin(terminal.try_clone().unwrap())
                .stdout(Stdio::null())
                .spawn()
                .expect("ffmpeg runs")
        })
        .collect();
    for mut run in runs {
        assert!(run.wait().unwrap().success());
    }
    assert_eq!(modes(&terminal), before);
}

/// A listener on this computer, at a port of its own.
fn listener() -> (TcpListener, SocketAddr) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let at = listener.local_addr().unwrap();
    (listener, at)
}

/// Where a listener was closed, nothing listens.
#[test]
fn nothing_listens_where_a_listener_was_closed() {
    let (listener, at) = listener();
    drop(listener);
    assert!(nothing_listens_at(at));
}

/// A listener that takes the connection and closes it listens.
#[test]
fn a_listener_that_takes_a_connection_and_closes_it_listens() {
    let (listener, at) = listener();
    let taking = thread::spawn(move || drop(listener.accept().unwrap()));
    assert!(!nothing_listens_at(at));
    taking.join().unwrap();
}

/// A connection taken and reset, as a listener closed while a process
/// starts resets it, is nothing listening.
#[test]
fn a_connection_taken_and_reset_is_nothing_listening() {
    let (listener, at) = listener();
    let resetting = thread::spawn(move || {
        let (taken, _) = listener.accept().unwrap();
        // Closed at once, with a reset rather than an end.
        let linger = libc::linger {
            l_onoff: 1,
            l_linger: 0,
        };
        // SAFETY: the option is a linger, as long as the length given, on
        // a socket the stream owns till it's dropped after.
        let set = unsafe {
            libc::setsockopt(
                taken.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_LINGER,
                (&raw const linger).cast(),
                size_of::<libc::linger>() as libc::socklen_t,
            )
        };
        assert_eq!(set, 0, "{}", io::Error::last_os_error());
    });
    assert!(nothing_listens_at(at));
    resetting.join().unwrap();
}
