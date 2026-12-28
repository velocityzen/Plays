//! Plays: the X11 client's event loop.

use std::cell::Cell;
use std::io::{BufRead as _, BufReader};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;

use test_skipped::Need;
use x11rb::protocol::randr::MonitorInfo;

use super::*;

/// An X server of a test's own, Xvfb, on a display it picked: one screen
/// of 1600 by 1000 pixels. It's killed as it goes.
pub(in crate::platform::linux::x11) struct Server {
    xvfb: Child,
    pub(in crate::platform::linux::x11) display: String,
}

impl Server {
    /// Started and ready, or `None` where Xvfb can't start, said so.
    pub(in crate::platform::linux::x11) fn start() -> Option<Self> {
        let started = Command::new("Xvfb")
            .args(["-displayfd", "1", "-screen", "0", "1600x1000x24"])
            .args(["-nolisten", "tcp"])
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

/// An event that a task's request read in, as it waited for its reply, is
/// handled before the loop waits again, though nothing more comes from the
/// server to wake it. A monitor set configures the root window anew, and
/// the server sends that event before its reply to the next request.
#[test]
fn an_event_a_task_read_in_is_handled_though_nothing_more_comes() {
    let Some(server) = Server::start() else {
        return;
    };
    let client = X11Client::connect(Some(&server.display)).unwrap();
    let heard = Rc::new(Cell::new(false));
    {
        let mut state = client.0.borrow_mut();
        let signal = state.common.signal.clone();
        let heard = heard.clone();
        state.common.callbacks.displays_change = Some(Box::new(move || {
            heard.set(true);
            signal.stop();
        }));
        let xcb = state.xcb_connection.clone();
        let root = xcb.setup().roots[0].root;
        state
            .common
            .foreground_executor
            .spawn(async move {
                let name = xcb.intern_atom(false, b"PLAYS-TEST").unwrap();
                let monitor = MonitorInfo {
                    name: name.reply().unwrap().atom,
                    primary: false,
                    automatic: false,
                    x: 0,
                    y: 0,
                    width: 800,
                    height: 1000,
                    width_in_millimeters: 200,
                    height_in_millimeters: 250,
                    outputs: Vec::new(),
                };
                xcb.randr_set_monitor(root, monitor).unwrap();
                xcb.get_input_focus().unwrap().reply().unwrap();
            })
            .detach();
    }
    // Waits till the displays change is heard.
    LinuxClient::run(&client);
    assert!(heard.get());
}
