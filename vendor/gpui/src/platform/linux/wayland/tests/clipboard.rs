use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use calloop::EventLoop;
use filedescriptor::Pipe;

use super::*;

/// The pipe and what came down it, once a read gives up waiting.
fn waiting(read: FileDescriptor) -> (FileDescriptor, Vec<u8>) {
    match read_fd_waiting(read, Duration::from_millis(10)).unwrap() {
        FdRead::Waiting(fd, read) => (fd, read),
        FdRead::Done(_) => panic!("read to the end of a pipe still open"),
    }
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
}

#[test]
fn a_cancelled_late_read_closes_its_pipe() {
    let event_loop = EventLoop::<()>::try_new().unwrap();
    let mut pipe = Pipe::new().unwrap();
    let (fd, read) = waiting(pipe.read);
    let late = LateRead::start(&event_loop.handle(), fd, read, Contents::Text).unwrap();
    late.cancel(&event_loop.handle());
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

#[test]
fn contents_are_read_as_upstream_reads_them() {
    assert_eq!(
        Contents::Text.item(b"one\r\ntwo".to_vec()),
        Some(ClipboardItem::new_string("one\ntwo".into()))
    );
    assert_eq!(Contents::Text.item(vec![0xff]), None);
    let bytes = vec![1, 2, 3];
    assert_eq!(
        Contents::Image(ImageFormat::Png).item(bytes.clone()),
        Some(ClipboardItem {
            entries: vec![ClipboardEntry::Image(Image {
                format: ImageFormat::Png,
                id: hash(&bytes),
                bytes,
            })],
        })
    );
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
    let start = Instant::now();
    assert_eq!(
        read_offer(&connection, &event_loop.handle(), &offer, &mut late),
        None
    );
    assert!(start.elapsed() >= READ_FD_WAIT, "it waited");
    assert!(late.is_some(), "and reads on");

    let start = Instant::now();
    assert_eq!(
        read_offer(&connection, &event_loop.handle(), &offer, &mut late),
        None
    );
    assert!(start.elapsed() < READ_FD_WAIT / 2, "not again");
    assert_eq!(offer.inner.asked.borrow().len(), 1, "nor asking again");

    let fd = offer.inner.kept.borrow_mut().pop().unwrap();
    File::from(fd).write_all(b"late").unwrap();
    event_loop
        .dispatch(Duration::from_secs(1), &mut ())
        .unwrap();
    let item = read_offer(&connection, &event_loop.handle(), &offer, &mut late);
    assert_eq!(item, Some(ClipboardItem::new_string("late".into())));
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
    let err = write.write_all(b"late").unwrap_err();
    assert_eq!(err.kind(), ErrorKind::BrokenPipe);
    assert!(clipboard.late_primary_read.is_some(), "the primary's own");

    clipboard.set_primary_offer(None);
    assert!(clipboard.late_primary_read.is_none());
    let err = primary_write.write_all(b"late").unwrap_err();
    assert_eq!(err.kind(), ErrorKind::BrokenPipe);
}
