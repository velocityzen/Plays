//! Plays: what other programs get from the clipboard, from an X server.

use std::mem::ManuallyDrop;

use x11rb::protocol::xproto::Window;

use super::super::client::tests::Server;
use super::*;

/// The clipboard of an app, served as [`Clipboard`] does, but not the one
/// that all of this process shares.
fn serving(server: &Server) -> (Arc<Inner>, JoinHandle<()>) {
    let ours = Arc::new(Inner::new(Some(&server.display)).unwrap());
    let serving = std::thread::spawn({
        let ours = ours.clone();
        move || serve_requests(ours).unwrap()
    });
    (ours, serving)
}

/// The app ends.
fn end((ours, serving): (Arc<Inner>, JoinHandle<()>)) {
    ours.server.conn.destroy_window(ours.server.win_id).unwrap();
    ours.server.conn.flush().unwrap();
    serving.join().unwrap();
}

/// Another program, which asks for the clipboard and waits for as long as it
/// takes.
pub(super) struct Other {
    pub(super) context: XContext,
    pub(super) atoms: Atoms,
}

impl Other {
    pub(super) fn new(server: &Server) -> Self {
        let context = XContext::new(Some(&server.display)).unwrap();
        let atoms = Atoms::new(&context.conn).unwrap().reply().unwrap();
        Self { context, atoms }
    }

    /// Asks for the clipboard as `format`. The type of what it then has.
    fn ask(&self, format: Atom) -> Option<Atom> {
        self.ask_in(self.atoms.ARBOARD_CLIPBOARD, format)
    }

    /// Asks for it in `property`.
    fn ask_in(&self, property: Atom, format: Atom) -> Option<Atom> {
        let conn = &self.context.conn;
        conn.convert_selection(
            self.context.win_id,
            self.atoms.CLIPBOARD,
            format,
            property,
            Time::CURRENT_TIME,
        )
        .unwrap();
        conn.flush().unwrap();
        loop {
            if let Event::SelectionNotify(event) = conn.wait_for_event().unwrap() {
                let given = (event.property != NONE).then(|| self.has(property, false));
                return given.map(|(format, _)| format);
            }
        }
    }

    /// What its `property` has, which it takes if `takes`.
    pub(super) fn has(&self, property: Atom, takes: bool) -> (Atom, Vec<u8>) {
        let window = self.context.win_id;
        let conn = &self.context.conn;
        let asked = conn.get_property(takes, window, property, AtomEnum::NONE, 0, u32::MAX / 4);
        let reply = asked.unwrap().reply().unwrap();
        (reply.type_, reply.value)
    }

    /// Takes that the clipboard comes in parts, so the first one comes.
    fn take_incr(&self) {
        self.has(self.atoms.ARBOARD_CLIPBOARD, true);
    }

    /// Waits for the next part.
    fn next_part(&self) -> (Atom, Vec<u8>) {
        self.next_part_in(self.atoms.ARBOARD_CLIPBOARD)
    }

    /// Waits for the next part in `property`.
    pub(super) fn next_part_in(&self, property: Atom) -> (Atom, Vec<u8>) {
        loop {
            if let Event::PropertyNotify(event) = self.context.conn.wait_for_event().unwrap()
                && (event.atom, event.state) == (property, Property::NEW_VALUE)
            {
                return self.has(property, true);
            }
        }
    }

    /// All the parts that still come.
    fn rest(&self) -> Vec<u8> {
        let mut all = Vec::new();
        loop {
            let (_, part) = self.next_part();
            if part.is_empty() {
                return all;
            }
            all.extend(part);
        }
    }

    /// All of the clipboard as `format`, and in how many parts it came.
    fn paste(&self, format: Atom) -> (Vec<u8>, usize) {
        let given = self.ask(format).expect("the clipboard has it");
        if given == format {
            return (self.has(self.atoms.ARBOARD_CLIPBOARD, true).1, 1);
        }
        assert_eq!(given, self.atoms.INCR);
        self.take_incr();
        let mut all = Vec::new();
        for parts in 0.. {
            let (type_, part) = self.next_part();
            assert_eq!(type_, format);
            if part.is_empty() {
                return (all, parts);
            }
            all.extend(part);
        }
        unreachable!()
    }

    pub(super) fn window(&self) -> Window {
        self.context.win_id
    }
}

pub(super) fn picture(size: usize) -> Vec<u8> {
    (0..size).map(|at| (at / 7) as u8).collect()
}

fn copy(ours: &Inner, bytes: Vec<u8>, format: Atom) {
    let data = vec![ClipboardData { bytes, format }];
    ours.write(data, ClipboardKind::Clipboard, WaitConfig::None)
        .unwrap();
    owns(ours);
}

/// The server's answer says that it knows whose the clipboard is. It can hear
/// another program ask before that.
fn owns(ours: &Inner) {
    assert!(ours.is_owner(ClipboardKind::Clipboard).unwrap());
}

/// A picture comes whole, small in one part, and big in many, also when it is
/// larger than any one request to the server.
#[test]
fn a_picture_of_any_size_comes_whole() {
    let Some(server) = Server::start() else {
        return;
    };
    let app = serving(&server);
    let other = Other::new(&server);
    let png = other.atoms.PNG__MIME;
    for (size, parts) in [
        (0, 1),
        (9, 1),
        (200_000, 1),
        (600_000, 3),
        (40_000_000, 153),
    ] {
        let bytes = picture(size);
        copy(&app.0, bytes.clone(), png);
        let (pasted, came_in) = other.paste(png);
        assert!(pasted == bytes, "{} of {size} bytes", pasted.len());
        assert_eq!(came_in, parts, "parts of {size} bytes");
    }
    end(app);
}

/// Two programs take the same picture at once, each at its own pace. One
/// that takes nothing holds up nobody.
#[test]
fn programs_take_a_picture_side_by_side() {
    let Some(server) = Server::start() else {
        return;
    };
    let app = serving(&server);
    let (slow, fast) = (Other::new(&server), Other::new(&server));
    let png = slow.atoms.PNG__MIME;
    let bytes = picture(1_000_000);
    copy(&app.0, bytes.clone(), png);
    assert_eq!(slow.ask(png), Some(slow.atoms.INCR));
    assert!(fast.paste(png).0 == bytes);
    // It gets the picture that it asked for, not the one copied since.
    copy(&app.0, picture(9), png);
    slow.take_incr();
    assert!(slow.rest() == bytes);
    end(app);
}

/// A program that goes as it takes a picture leaves the clipboard to the
/// others.
#[test]
fn a_program_that_goes_leaves_the_clipboard_to_others() {
    let Some(server) = Server::start() else {
        return;
    };
    let app = serving(&server);
    let gone = Other::new(&server);
    let png = gone.atoms.PNG__MIME;
    let bytes = picture(1_000_000);
    copy(&app.0, bytes.clone(), png);
    assert_eq!(gone.ask(png), Some(gone.atoms.INCR));
    gone.context.conn.destroy_window(gone.window()).unwrap();
    gone.context.conn.flush().unwrap();
    drop(gone);
    let other = Other::new(&server);
    assert!(other.paste(png).0 == bytes);
    end(app);
}

/// A picture is offered as its own format, and as no text.
#[test]
fn a_picture_is_offered_as_its_format() {
    let Some(server) = Server::start() else {
        return;
    };
    let app = serving(&server);
    // Not dropped, as that ends the clipboard that the process shares.
    let clipboard = ManuallyDrop::new(Clipboard {
        inner: app.0.clone(),
    });
    let jpeg = Image::from_bytes(ImageFormat::Jpeg, picture(9));
    let set = |item: ClipboardItem| {
        clipboard
            .set_item(&item, ClipboardKind::Clipboard, WaitConfig::None)
            .unwrap();
        owns(&app.0);
    };
    set(jpeg.into());
    let other = Other::new(&server);
    assert_eq!(other.paste(other.atoms.JPEG_MIME), (picture(9), 1));
    assert_eq!(other.ask(other.atoms.PNG__MIME), None);
    assert_eq!(other.ask(other.atoms.UTF8_STRING), None);
    set(ClipboardItem::new_string("text".into()));
    let text = (b"text".to_vec(), 1);
    assert_eq!(other.paste(other.atoms.UTF8_STRING), text);
    assert_eq!(other.ask(other.atoms.JPEG_MIME), None);
    end(app);
}

/// As the app ends, it gives a picture to the clipboard manager, and waits
/// until that has all of its parts. The manager can say that it is done
/// before it asks for the picture.
#[test]
fn a_clipboard_manager_has_a_picture_once_it_took_every_part() {
    let Some(server) = Server::start() else {
        return;
    };
    let app = serving(&server);
    let manager = Other::new(&server);
    let png = manager.atoms.PNG__MIME;
    let bytes = picture(600_000);
    copy(&app.0, bytes.clone(), png);
    *app.0.handover_state.lock() = ManagerHandoverState::InProgress;
    let done = SelectionNotifyEvent {
        response_type: SELECTION_NOTIFY_EVENT,
        sequence: 0,
        time: Time::CURRENT_TIME.into(),
        requestor: app.0.server.win_id,
        selection: manager.atoms.CLIPBOARD_MANAGER,
        target: manager.atoms.SAVE_TARGETS,
        property: NONE,
    };
    let conn = &manager.context.conn;
    conn.send_event(false, app.0.server.win_id, EventMask::NO_EVENT, done)
        .unwrap();
    assert_eq!(manager.ask(png), Some(manager.atoms.INCR));
    // Once this is answered, the app is done with the request before it.
    let elsewhere = manager.atoms.SAVE_TARGETS;
    assert!(manager.ask_in(elsewhere, manager.atoms.TARGETS).is_some());
    assert_eq!(
        *app.0.handover_state.lock(),
        ManagerHandoverState::InProgress
    );
    manager.take_incr();
    assert!(manager.rest() == bytes);
    let mut handover = app.0.handover_state.lock();
    while *handover != ManagerHandoverState::Finished {
        app.0.handover_cv.wait(&mut handover);
    }
    drop(handover);
    end(app);
}
