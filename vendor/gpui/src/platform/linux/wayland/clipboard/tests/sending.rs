//! Plays: what other programs get from the clipboard.

use std::io::Read as _;
use std::time::Duration;

use calloop::EventLoop;
use filedescriptor::Pipe;

use super::*;
use crate::ImageFormat;

fn picture(format: ImageFormat, size: usize) -> Image {
    let bytes = (0..size).map(|at| (at / 7) as u8).collect();
    Image::from_bytes(format, bytes)
}

/// The end that another program gives to write to, which waits for its
/// reader, and the end that it reads.
fn pipe() -> (OwnedFd, FileDescriptor) {
    let Pipe { read, write } = Pipe::new().unwrap();
    // SAFETY: `into_raw_fd` gives the descriptor away.
    let write = unsafe { OwnedFd::from_raw_fd(write.into_raw_fd()) };
    (write, read)
}

#[test]
fn text_is_offered_as_text_and_a_picture_as_its_format() {
    let text = ClipboardItem::new_string("one".into());
    assert_eq!(mime_types(&text), TEXT_MIME_TYPES);
    for mime_type in TEXT_MIME_TYPES {
        assert_eq!(bytes_as(&text, mime_type), Some(b"one".to_vec()));
    }

    let png = picture(ImageFormat::Png, 9);
    let item = ClipboardItem::new_image(&png);
    assert_eq!(mime_types(&item), ["image/png"]);
    assert_eq!(bytes_as(&item, "image/png"), Some(png.bytes));
    assert_eq!(bytes_as(&item, "image/jpeg"), None);
    assert_eq!(bytes_as(&item, "text/plain"), None, "it has no text");
}

/// A program that reads late, or bit by bit, gets all of a picture, and the
/// loop does not wait for it meanwhile.
#[test]
fn a_picture_goes_as_fast_as_it_is_read() {
    let mut event_loop = EventLoop::<()>::try_new().unwrap();
    let bytes = picture(ImageFormat::Png, 1_000_000).bytes;
    let (write, mut read) = pipe();
    send_down(&event_loop.handle(), write, bytes.clone()).unwrap();
    // Nothing is read yet. A write that waits would never come back.
    event_loop.dispatch(Duration::ZERO, &mut ()).unwrap();
    event_loop.dispatch(Duration::ZERO, &mut ()).unwrap();

    read.set_non_blocking(true).unwrap();
    let mut got = Vec::new();
    let mut part = [0; 10_000];
    loop {
        match read.read(&mut part) {
            Ok(0) => break,
            Ok(size) => got.extend_from_slice(&part[..size]),
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                event_loop.dispatch(Duration::ZERO, &mut ()).unwrap();
            }
            Err(err) => panic!("{err}"),
        }
    }
    assert!(got == bytes, "{} of {} bytes", got.len(), bytes.len());
}

/// Once a program closes its end, before it has all or after, nothing more
/// is sent, and the pipe is closed on this side too.
#[test]
fn a_program_that_stops_reading_ends_it() {
    let mut event_loop = EventLoop::<()>::try_new().unwrap();
    let (write, read) = pipe();
    let sending = send_down(&event_loop.handle(), write, vec![1; 1_000_000]).unwrap();
    event_loop.dispatch(Duration::ZERO, &mut ()).unwrap();
    assert!(event_loop.handle().update(&sending).is_ok(), "it goes on");
    drop(read);
    // Waits, as a process that another test starts at this moment has a copy
    // of that end until it runs its own program.
    event_loop.dispatch(None, &mut ()).unwrap();
    assert!(event_loop.handle().update(&sending).is_err(), "it ended");
}
