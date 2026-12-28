//! Plays: a read of the clipboard that gave up waiting for its owner,
//! going on on the event loop, and its offer not read again till it ends.

use std::fs::File;
use std::io::{ErrorKind, Write as _};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use calloop::EventLoop;

use super::super::*;
use super::*;
use crate::platform::linux::platform::read_fd_waiting;

/// The pipe and what came down it, once a read gives up waiting.
fn waiting(read: FileDescriptor) -> (FileDescriptor, Vec<u8>) {
    match read_fd_waiting(read, Duration::ZERO).unwrap() {
        FdRead::Waiting(fd, read) => (fd, read),
        FdRead::Done(_) => panic!("read to the end of a pipe still open"),
    }
}

/// Waits till nobody has the end of `pipe` that is read. A process that
/// another test starts at this moment has a copy of it until it runs its own
/// program.
fn wait_till_closed(pipe: &FileDescriptor) {
    let mut closed = [filedescriptor::pollfd {
        fd: pipe.as_raw_fd(),
        events: 0,
        revents: 0,
    }];
    filedescriptor::poll(&mut closed, None).unwrap();
}

#[test]
fn a_late_read_takes_what_the_owner_sends_after_the_wait() {
    let mut event_loop = EventLoop::<()>::try_new().unwrap();
    let mut pipe = Pipe::new().unwrap();
    pipe.write.write_all(b"early ").unwrap();
    let (fd, read) = waiting(pipe.read);
    let late = LateRead::start(&event_loop.handle(), fd, read, Contents::Text).unwrap();

    pipe.write.write_all(b"late").unwrap();
    event_loop.dispatch(Duration::ZERO, &mut ()).unwrap();
    assert_eq!(*late.state.borrow(), Late::Reading);

    drop(pipe.write);
    event_loop
        .dispatch(Duration::from_secs(1), &mut ())
        .unwrap();
    assert_eq!(*late.state.borrow(), Late::Read(b"early late".to_vec()));
    assert_eq!(late.contents, Contents::Text);

    // Done, it's off the loop, which doesn't read the pipe again.
    event_loop.dispatch(Duration::ZERO, &mut ()).unwrap();
    assert_eq!(*late.state.borrow(), Late::Read(b"early late".to_vec()));
}

#[test]
fn a_cancelled_late_read_closes_its_pipe() {
    let event_loop = EventLoop::<()>::try_new().unwrap();
    let mut pipe = Pipe::new().unwrap();
    let (fd, read) = waiting(pipe.read);
    let late = LateRead::start(&event_loop.handle(), fd, read, Contents::Text).unwrap();
    late.cancel(&event_loop.handle());
    wait_till_closed(&pipe.write);
    let err = pipe.write.write_all(b"late").unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::BrokenPipe);
}

#[test]
fn cancelling_a_late_read_that_ended_leaves_the_loop_as_it_is() {
    let mut event_loop = EventLoop::<u32>::try_new().unwrap();
    let pipe = Pipe::new().unwrap();
    let (fd, read) = waiting(pipe.read);
    let late = LateRead::start(&event_loop.handle(), fd, read, Contents::Text).unwrap();
    drop(pipe.write);
    let mut pinged = 0;
    event_loop
        .dispatch(Duration::from_secs(1), &mut pinged)
        .unwrap();
    assert_eq!(*late.state.borrow(), Late::Read(Vec::new()));

    let (ping, source) = calloop::ping::make_ping().unwrap();
    event_loop
        .handle()
        .insert_source(source, |_, _, pinged| *pinged += 1)
        .unwrap();
    late.cancel(&event_loop.handle());
    ping.ping();
    event_loop
        .dispatch(Duration::from_secs(1), &mut pinged)
        .unwrap();
    assert_eq!(pinged, 1);
}

/// A selection's owner as the tests play it: it sends what `sends` has for
/// the type asked, or, `silent`, never answers, keeping its end of each pipe.
#[derive(Default)]
struct Owner {
    sends: Vec<(&'static str, Vec<u8>)>,
    silent: bool,
    asked: RefCell<Vec<String>>,
    kept: RefCell<Vec<OwnedFd>>,
}

impl ReceiveData for Owner {
    fn receive_data(&self, mime_type: String, fd: BorrowedFd<'_>) {
        let fd = fd.try_clone_to_owned().unwrap();
        self.asked.borrow_mut().push(mime_type.clone());
        if self.silent {
            self.kept.borrow_mut().push(fd);
        } else if let Some((_, bytes)) = self.sends.iter().find(|(sent, _)| *sent == mime_type) {
            File::from(fd).write_all(bytes).unwrap();
        }
    }
}

/// `owner`'s offer of `types`.
fn offer(owner: Owner, types: &[&str]) -> DataOffer<Owner> {
    let mut offer = DataOffer::new(owner);
    for mime_type in types {
        offer.add_mime_type(mime_type.to_string());
    }
    offer
}

/// A connection to no compositor, which reads flush, and its other end.
fn connection() -> (Connection, UnixStream) {
    let (ours, theirs) = UnixStream::pair().unwrap();
    (Connection::from_socket(ours).unwrap(), theirs)
}

#[test]
fn an_offer_is_read_as_text_before_an_image() {
    let (connection, _compositor) = connection();
    let event_loop = EventLoop::<()>::try_new().unwrap();
    let owner = Owner {
        sends: vec![
            ("image/png", vec![1, 2, 3]),
            ("UTF8_STRING", b"text".to_vec()),
        ],
        ..Owner::default()
    };
    let offer = offer(owner, &["image/png", "UTF8_STRING"]);
    let mut late = None;
    let item = read_offer(&connection, &event_loop.handle(), &offer, &mut late);
    assert_eq!(item, Some(ClipboardItem::new_string("text".into())));
    assert!(late.is_none());
    assert_eq!(*offer.inner.asked.borrow(), ["UTF8_STRING"]);
}

#[test]
fn an_owner_that_never_answers_costs_one_wait_and_what_it_sends_late_is_read_next() {
    let (connection, _compositor) = connection();
    let mut event_loop = EventLoop::<()>::try_new().unwrap();
    let owner = Owner {
        silent: true,
        ..Owner::default()
    };
    let offer = offer(owner, &["UTF8_STRING"]);
    let mut late = None;
    assert_eq!(
        read_offer(&connection, &event_loop.handle(), &offer, &mut late),
        None
    );
    assert!(late.is_some(), "it gave up waiting, and reads on");

    assert_eq!(
        read_offer(&connection, &event_loop.handle(), &offer, &mut late),
        None
    );
    assert!(late.is_some(), "still reading on");
    assert_eq!(offer.inner.asked.borrow().len(), 1, "not asking again");

    let fd = offer.inner.kept.borrow_mut().pop().unwrap();
    File::from(fd).write_all(b"late").unwrap();
    event_loop
        .dispatch(Duration::from_secs(1), &mut ())
        .unwrap();
    let item = read_offer(&connection, &event_loop.handle(), &offer, &mut late);
    assert_eq!(item, Some(ClipboardItem::new_string("late".into())));
}

/// A late read that failed leaves its offer unread from then on, giving
/// nothing.
#[test]
fn a_late_read_that_failed_leaves_its_offer_unread() {
    let (connection, _compositor) = connection();
    let event_loop = EventLoop::<()>::try_new().unwrap();
    let owner = Owner {
        sends: vec![("UTF8_STRING", b"text".to_vec())],
        ..Owner::default()
    };
    let offer = offer(owner, &["UTF8_STRING"]);
    let pipe = Pipe::new().unwrap();
    let (fd, read) = waiting(pipe.read);
    let mut late = LateRead::start(&event_loop.handle(), fd, read, Contents::Text);
    *late.as_ref().unwrap().state.borrow_mut() = Late::Failed;
    assert_eq!(
        read_offer(&connection, &event_loop.handle(), &offer, &mut late),
        None
    );
    assert!(late.is_none(), "done with");
    assert_eq!(
        read_offer(&connection, &event_loop.handle(), &offer, &mut late),
        None,
        "nor read again"
    );
    assert!(offer.inner.asked.borrow().is_empty(), "never asked");
    drop(pipe.write);
}

#[test]
fn a_new_selection_drops_its_late_read() {
    let (connection, _compositor) = connection();
    let event_loop = EventLoop::<WaylandClientStatePtr>::try_new().unwrap();
    let handle = event_loop.handle();
    let start = || {
        let pipe = Pipe::new().unwrap();
        let (fd, read) = waiting(pipe.read);
        (
            pipe.write,
            LateRead::start(&handle, fd, read, Contents::Text),
        )
    };
    let mut clipboard = Clipboard::new(connection, handle.clone());
    let (mut write, late) = start();
    let (mut primary_write, primary_late) = start();
    clipboard.late_read = late;
    clipboard.late_primary_read = primary_late;

    clipboard.set_offer(None);
    assert!(clipboard.late_read.is_none());
    wait_till_closed(&write);
    let err = write.write_all(b"late").unwrap_err();
    assert_eq!(err.kind(), ErrorKind::BrokenPipe);
    assert!(clipboard.late_primary_read.is_some(), "the primary's own");

    clipboard.set_primary_offer(None);
    assert!(clipboard.late_primary_read.is_none());
    wait_till_closed(&primary_write);
    let err = primary_write.write_all(b"late").unwrap_err();
    assert_eq!(err.kind(), ErrorKind::BrokenPipe);
}
