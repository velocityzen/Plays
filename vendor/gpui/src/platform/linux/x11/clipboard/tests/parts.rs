//! Plays: data in parts, without a clipboard: which windows it still goes to.

use super::super::super::client::tests::Server;
use super::super::XContext;
use super::super::tests::{Other, picture};
use super::*;

/// What sends data in parts, and hears of the windows that get it.
struct Sender {
    context: XContext,
    parts: Parts,
}

impl Sender {
    fn new(server: &Server) -> Self {
        Self {
            context: XContext::new(Some(&server.display)).unwrap(),
            parts: Parts::default(),
        }
    }

    /// Tells `other` that `size` bytes come in `property`, and `other` takes
    /// that.
    fn start(&mut self, other: &Other, property: Atom, size: usize) {
        let data = ClipboardData {
            bytes: picture(size),
            format: other.atoms.PNG__MIME,
        };
        let to = (other.window(), property);
        let conn = &self.context.conn;
        self.parts.start(conn, to, data, other.atoms.INCR).unwrap();
        conn.flush().unwrap();
        assert_eq!(other.next_part_in(property).0, other.atoms.INCR);
    }

    /// Waits until a window took a part or is gone. Returns whether one got its
    /// last part.
    fn hear(&mut self) -> bool {
        let conn = &self.context.conn;
        loop {
            let event = conn.wait_for_event().unwrap();
            let of_ours =
                matches!(&event, Event::PropertyNotify(event) if event.state != Property::DELETE);
            let last = self.parts.hear(conn, &event).unwrap();
            if !of_ours {
                return last;
            }
        }
    }

    /// Sends the rest of what goes to `other` in `property`.
    fn finish(&mut self, other: &Other, property: Atom) -> usize {
        let mut size = 0;
        loop {
            let last = self.hear();
            let part = other.next_part_in(property).1;
            size += part.len();
            assert_eq!(last, part.is_empty());
            if last {
                return size;
            }
        }
    }
}

/// Once a window has all of one thing, it still gets the others.
#[test]
fn a_window_takes_two_things_at_once() {
    let Some(server) = Server::start() else {
        return;
    };
    let (mut sender, other) = (Sender::new(&server), Other::new(&server));
    let (one, two) = (other.atoms.ARBOARD_CLIPBOARD, other.atoms.SAVE_TARGETS);
    sender.start(&other, one, 300_000);
    assert_eq!(sender.finish(&other, one), 300_000);
    assert_eq!(sender.parts.len(), 0, "done with");

    sender.start(&other, one, 0);
    sender.start(&other, two, 600_000);
    assert_eq!(sender.parts.len(), 2);
    // The one that is empty is over first.
    assert!(sender.hear());
    assert_eq!(sender.parts.len(), 1);
    assert_eq!(sender.finish(&other, two), 600_000);
    assert_eq!(sender.parts.len(), 0);
}

/// The data for a window that is gone is let go of, whether it went before
/// the first part or in the middle.
#[test]
fn nothing_is_kept_for_a_window_that_is_gone() {
    let Some(server) = Server::start() else {
        return;
    };
    let mut sender = Sender::new(&server);
    let gone = Other::new(&server);
    let property = gone.atoms.ARBOARD_CLIPBOARD;
    let stays = Other::new(&server);
    sender.start(&stays, property, 600_000);
    assert!(!sender.hear());
    sender.start(&gone, property, 600_000);
    assert!(!sender.hear());
    gone.context.conn.destroy_window(gone.window()).unwrap();
    gone.context.conn.flush().unwrap();
    sender.hear();
    assert_eq!(sender.parts.len(), 1);

    let data = ClipboardData {
        bytes: picture(600_000),
        format: gone.atoms.PNG__MIME,
    };
    let conn = &sender.context.conn;
    let to = (gone.window(), property);
    (sender.parts.start(conn, to, data, gone.atoms.INCR)).unwrap();
    conn.flush().unwrap();
    assert_eq!(sender.parts.len(), 2);
    sender.hear();
    assert_eq!(sender.parts.len(), 1);
}
