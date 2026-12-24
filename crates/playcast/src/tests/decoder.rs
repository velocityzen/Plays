use std::sync::mpsc;

use super::*;
use crate::buffer::Decoded;
use crate::decode::{Out, Picture, Sound};
use crate::testing::ignored;

const FILE: &str = "embeddedmov_textexcerpt.mp4";

/// A frame of it, in seconds.
const FRAME: f64 = 1001.0 / 24000.0;

/// The times of the pictures decoded, till it has `most`.
struct Times {
    pictures: Vec<f64>,
    most: usize,
}

impl Out for Times {
    fn picture(&mut self, picture: Picture) -> bool {
        // A file has no versions.
        assert_eq!(picture.version, None);
        self.pictures.push(picture.time);
        self.pictures.len() < self.most
    }

    fn sound(&mut self, _: Sound) -> bool {
        true
    }
}

/// A buffer holding `bytes`, a file fetched in ranges.
fn holding(bytes: &[u8]) -> (Arc<Buffer>, File) {
    let buffer = Buffer::new();
    let file = File {
        whole: Some(bytes.len() as u64),
        ranged: true,
    };
    buffer.found_file(file);
    buffer.put_bytes(0, bytes);
    (buffer, file)
}

/// A file read from what's kept decodes from its start, and from where
/// it's sought to.
#[test]
fn a_file_decodes_from_what_is_kept() {
    let Some(path) = ignored(FILE) else {
        return;
    };
    ffmpeg_safe::init().unwrap();
    let (buffer, file) = holding(&std::fs::read(path).unwrap());
    let armed = Arc::new(AtomicU64::new(0));
    let mut input = open(&buffer, file, &armed).expect("it opens");
    let mut decoding = Decoding::new(48_000);
    let mut times = Times {
        pictures: Vec::new(),
        most: 48,
    };
    assert_eq!(decoding.file(&mut input, 0.0, &mut times), Ok(false));
    assert!(times.pictures[0].abs() < 1e-6, "{}", times.pictures[0]);
    let streams = decoding.streams();
    assert_eq!(streams.video.unwrap().codec, "h264");
    assert_eq!(streams.sound.unwrap().codec, "aac");
    assert!(
        times
            .pictures
            .windows(2)
            .all(|pair| (pair[1] - pair[0] - FRAME).abs() < 1e-3)
    );

    let to = 10.0;
    let at = (decoding.file_time(&input, to) * 1e6) as i64;
    input.seek(at, ..at).unwrap();
    decoding.reset();
    let mut times = Times {
        pictures: Vec::new(),
        most: 24,
    };
    assert_eq!(decoding.file(&mut input, to, &mut times), Ok(false));
    assert!(
        (times.pictures[0] - to).abs() < FRAME,
        "{}",
        times.pictures[0]
    );
}

/// The clip of Plays' own tests.
fn clip() -> Vec<u8> {
    std::fs::read(crate::testing::Sent::file()).unwrap()
}

/// What its buffer says of it once it's told `done` holds of that.
fn once(buffer: &Buffer, told: &mpsc::Receiver<()>, done: impl Fn(Decoded) -> bool) -> Decoded {
    loop {
        let decoded = buffer.decoded();
        if done(decoded) {
            return decoded;
        }
        told.recv().expect("told of more");
    }
}

/// The loader hears how far the decoder is, once it gave something, for
/// what plays and for each seek; past the end it can give nothing.
#[test]
fn how_far_it_decoded_is_told() {
    let bytes = clip();
    let (buffer, _) = holding(&bytes);
    let (tell, told) = mpsc::channel();
    buffer.when_told(Box::new(move || tell.send(()).unwrap_or_default()));
    let screen = Screen::new(Arc::clone(&buffer));
    start(Arc::clone(&buffer), Arc::clone(&screen), 48_000);
    let given = |decoded| matches!(decoded, Decoded::To(_));
    let Decoded::To(place) = once(&buffer, &told, given) else {
        unreachable!();
    };
    assert!(place.time < 2.1, "{place:?}");
    assert!((1..=bytes.len() as u64).contains(&place.byte), "{place:?}");
    buffer.seek(1.0);
    let Decoded::To(place) = once(&buffer, &told, given) else {
        unreachable!();
    };
    assert!((0.9..2.1).contains(&place.time), "{place:?}");
    buffer.seek(60.0);
    once(&buffer, &told, |decoded| decoded == Decoded::Unknown);
    buffer.stop();
}

/// What can't be decoded isn't waited for, after a seek neither.
#[test]
fn what_can_not_be_decoded_is_not_waited_for() {
    let (buffer, _) = holding(&b"not media at all ".repeat(1000));
    let (tell, told) = mpsc::channel();
    buffer.when_told(Box::new(move || tell.send(()).unwrap_or_default()));
    let screen = Screen::new(Arc::clone(&buffer));
    start(Arc::clone(&buffer), Arc::clone(&screen), 48_000);
    once(&buffer, &told, |decoded| decoded == Decoded::Unknown);
    buffer.seek(1.0);
    once(&buffer, &told, |decoded| decoded == Decoded::Unknown);
    buffer.stop();
}

/// What isn't media doesn't open, and a read that waits is let go by a
/// stop.
#[test]
fn what_is_not_media_does_not_open() {
    ffmpeg_safe::init().unwrap();
    let (buffer, file) = holding(&b"not media at all ".repeat(1000));
    let armed = Arc::new(AtomicU64::new(0));
    assert!(open(&buffer, file, &armed).is_none());

    // Half of it, and stopped: it doesn't open, and doesn't wait.
    let Some(path) = ignored(FILE) else {
        return;
    };
    let bytes = std::fs::read(path).unwrap();
    let buffer = Buffer::new();
    let file = File {
        whole: Some(bytes.len() as u64),
        ranged: true,
    };
    buffer.found_file(file);
    buffer.put_bytes(0, &bytes[..1000]);
    buffer.stop();
    assert!(open(&buffer, file, &armed).is_none());
}

/// A file whose opening a seek interrupts is opened again, for that seek.
#[test]
fn a_file_a_seek_interrupts_is_opened_again() {
    let Some(path) = ignored(FILE) else {
        return;
    };
    ffmpeg_safe::init().unwrap();
    let (buffer, file) = holding(&std::fs::read(path).unwrap());
    buffer.seek(5.0);
    // Armed for what played before the seek.
    let armed = Arc::new(AtomicU64::new(0));
    assert!(open(&buffer, file, &armed).is_some());
    assert_eq!(armed.load(Ordering::Relaxed), 1);
}
