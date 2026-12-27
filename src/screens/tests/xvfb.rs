//! An X server for the tests that need one.

use std::io::{BufRead as _, BufReader};
use std::process::{Child, Command, Stdio};

use test_skipped::Need;

/// An X server of a test's own, Xvfb, on a display it picked: one screen
/// of 1600 by 1000 pixels. It's killed as it goes.
pub struct Server {
    xvfb: Child,
    pub display: String,
}

impl Server {
    /// Started and ready, or `None` where Xvfb can't start, said so.
    pub fn start() -> Option<Self> {
        Self::start_on(None)
    }

    /// As `start`, on `display`, or on the lowest one free.
    pub fn start_on(display: Option<&str>) -> Option<Self> {
        let started = Command::new("Xvfb")
            .args(display)
            .args(["-displayfd", "1", "-screen", "0", "1600x1000x24"])
            .args(["-nolisten", "tcp"])
            // Else it is as new once its last client goes, its modes gone.
            .arg("-noreset")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let mut xvfb = match started {
            Ok(xvfb) => xvfb,
            Err(err) => {
                test_skipped::skip(Need::X11, &format!("Xvfb can't start: {err}"));
                return None;
            }
        };
        // Its display's number, said once it takes connections.
        let mut number = String::new();
        BufReader::new(xvfb.stdout.take().unwrap())
            .read_line(&mut number)
            .unwrap();
        assert!(!number.trim().is_empty(), "Xvfb said no display");
        Some(Self {
            xvfb,
            display: format!(":{}", number.trim()),
        })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.xvfb.kill().ok();
        self.xvfb.wait().ok();
    }
}
