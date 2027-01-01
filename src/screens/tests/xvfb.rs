//! An X server for the tests that need one.

use std::fs;
use std::io::{BufRead as _, BufReader, ErrorKind};
use std::os::fd::OwnedFd;
use std::os::linux::net::SocketAddrExt as _;
use std::os::unix::net::{SocketAddr, UnixDatagram};
use std::process::{Child, Command, Stdio};

use test_skipped::Need;

/// The lowest display a test takes: past those of the computer's own X
/// servers, which take the lowest free.
const FIRST: u32 = 1000;

/// An X server of a test's own, Xvfb, on a display of the test's own: one
/// screen of 1600 by 1000 pixels. It's killed as it goes.
pub struct Server {
    xvfb: Child,
    claim: Claim,
    pub display: String,
}

impl Server {
    /// Started and ready, or `None` where Xvfb can't start, said so.
    pub fn start() -> Option<Self> {
        let claim = Claim::take();
        match claim.serve() {
            Ok(xvfb) => Some(Self {
                xvfb,
                display: format!(":{}", claim.number),
                claim,
            }),
            Err(err) => {
                test_skipped::skip(Need::X11, &format!("Xvfb can't start: {err}"));
                None
            }
        }
    }

    /// It ends, as at a logout. No other test's starts on its display.
    pub fn end(&mut self) {
        self.xvfb.kill().ok();
        self.xvfb.wait().ok();
        // Killed, it leaves the file that says whose the display is, by its
        // process's number, which another process may have next.
        fs::remove_file(format!("/tmp/.X{}-lock", self.claim.number)).ok();
    }

    /// Another starts on the display once it ended, with nothing of it.
    pub fn start_again(&mut self) {
        self.xvfb = self.claim.serve().unwrap();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.end();
    }
}

/// A display that no other test takes, in this process or another, whether
/// a server runs on it or not. One that Xvfb picks is the lowest free, and
/// so the next to start takes it once that ends.
struct Claim {
    number: u32,
    /// Bound to a name that one socket alone has at a time, and that is
    /// free again once nothing holds it.
    held: UnixDatagram,
}

impl Claim {
    fn take() -> Self {
        let claim = (FIRST..).find_map(|number| {
            let name = format!("plays-test-display-{number}");
            let address = SocketAddr::from_abstract_name(name).unwrap();
            match UnixDatagram::bind_addr(&address) {
                Ok(held) => Some(Self { number, held }),
                Err(err) if err.kind() == ErrorKind::AddrInUse => None,
                Err(err) => panic!("no display to take: {err}"),
            }
        });
        claim.unwrap()
    }

    /// Xvfb on the display, ready.
    fn serve(&self) -> std::io::Result<Child> {
        // It holds the display too, should it outlive this process.
        let held = OwnedFd::from(self.held.try_clone()?);
        let mut xvfb = Command::new("Xvfb")
            .arg(format!(":{}", self.number))
            .args(["-displayfd", "1", "-screen", "0", "1600x1000x24"])
            .args(["-nolisten", "tcp"])
            // Else it is as new once its last client goes, its modes gone.
            .arg("-noreset")
            .stdin(held)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        // Its display's number, said once it takes connections.
        let mut number = String::new();
        BufReader::new(xvfb.stdout.take().unwrap())
            .read_line(&mut number)
            .unwrap();
        assert_eq!(number.trim(), self.number.to_string(), "its display");
        Ok(xvfb)
    }
}
