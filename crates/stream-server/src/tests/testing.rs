use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::process::Stdio;

use super::ffmpeg;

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
