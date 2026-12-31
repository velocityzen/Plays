use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use ffmpeg::error::EIO;
use ffmpeg::format::context::StreamIo;

use super::*;
use crate::testing::{http, made, stream_media};

/// The picture's stream and the sound's, in the film.
pub(super) const PICTURE: usize = 0;
pub(super) const SOUND: usize = 1;

/// Four seconds of a picture with a keyframe each second, and its sound.
pub(super) fn film() -> PathBuf {
    let stream = stream_media().join("stream.ts");
    made::media("whole.mkv", &["-i", stream.to_str().unwrap(), "-c", "copy"])
}

fn opened(path: &Path) -> anyhow::Result<Input> {
    Ok(ffmpeg_safe::input_file(path)?)
}

/// The streams of `input`, a seek going by the picture's.
fn keyed(input: &Input) -> (Vec<Stream>, usize) {
    let streams = input.streams().map(|stream| Stream {
        time_base: f64::from(stream.time_base()),
        picture: stream.index() == PICTURE,
    });
    (streams.collect(), PICTURE)
}

/// The film, which keeps `max_kept` bytes and counts in `again` how often
/// it's opened again.
pub(super) fn film_keeping(
    max_kept: usize,
    again: &Arc<AtomicUsize>,
) -> Whole<impl Fn() -> anyhow::Result<Input> + use<>, impl Fn() -> bool + use<>> {
    let (path, again) = (film(), again.clone());
    let input = opened(&path).unwrap();
    let keyed = keyed(&input);
    let reopen = move || {
        again.fetch_add(1, Ordering::Relaxed);
        opened(&path)
    };
    let mut whole = Whole::new(input, reopen, || false, keyed);
    whole.max_kept = max_kept;
    whole
}

/// What a packet is: its stream, its time in seconds, whether it's a
/// keyframe, and its size.
pub(super) type Is = (usize, f64, bool, usize);

pub(super) fn is(packet: &Packet) -> Is {
    // The film's times are in milliseconds.
    let time = packet_time(packet, 0.001).unwrap();
    (packet.stream(), time, packet.is_key(), packet.size())
}

/// All that `feed` still reads.
pub(super) fn rest(feed: &mut impl Feed) -> Vec<Is> {
    let mut read = Vec::new();
    loop {
        match feed.read() {
            Ok(packet) => read.push(is(&packet)),
            Err(err) => {
                assert_eq!(err, ffmpeg::Error::Eof);
                return read;
            }
        }
    }
}

/// `seconds` as a seek has it.
pub(super) fn micros(seconds: f64) -> i64 {
    (seconds * AV_TIME_BASE) as i64
}

/// Read on to the first packet of the picture from `seconds` on.
fn read_to_picture(feed: &mut impl Feed, seconds: f64) {
    while let Ok(packet) = feed.read() {
        let (stream, time, ..) = is(&packet);
        if stream == PICTURE && time >= seconds {
            return;
        }
    }
    panic!("no picture from {seconds} on");
}

fn first_picture(read: &[Is]) -> Is {
    *read.iter().find(|is| is.0 == PICTURE).unwrap()
}

#[test]
fn what_is_kept_is_read_again_without_opening_the_file() {
    let again = Arc::default();
    let mut whole = film_keeping(MAX_KEPT, &again);
    let all = rest(&mut whole);
    whole.seek_before(0, None).unwrap();
    assert_eq!(rest(&mut whole), all);
    whole.seek_before(micros(2.5), None).unwrap();
    let from = rest(&mut whole);
    assert!(all.ends_with(&from));
    assert!(
        (1.5..=2.5).contains(&from[0].1) && from[0].2,
        "{:?}",
        from[0]
    );
    whole.seek_after(micros(2.5)).unwrap();
    let from = rest(&mut whole);
    assert!(
        (2.5..=3.5).contains(&from[0].1) && from[0].2,
        "{:?}",
        from[0]
    );
    assert_eq!(again.load(Ordering::Relaxed), 0);
}

#[test]
fn an_older_place_is_read_in_the_file_opened_again() {
    let again = Arc::default();
    let all = rest(&mut film_keeping(MAX_KEPT, &again));
    let mut whole = film_keeping(0, &again);
    read_to_picture(&mut whole, 3.5);
    assert!(whole.kept.len() <= 1, "it keeps {}", whole.kept.len());
    whole.seek_before(micros(1.5), None).unwrap();
    assert_eq!(again.load(Ordering::Relaxed), 1);
    let from = rest(&mut whole);
    assert!(all.ends_with(&from));
    assert!(
        (0.5..=1.5).contains(&from[0].1) && from[0].2,
        "{:?}",
        from[0]
    );
}

#[test]
fn a_seek_past_what_is_read_reads_on_without_opening_the_file() {
    let again = Arc::default();
    let mut whole = film_keeping(MAX_KEPT, &again);
    whole.seek_before(micros(3.2), None).unwrap();
    let first = rest(&mut whole)[0];
    assert!((2.2..=3.2).contains(&first.1) && first.2, "{first:?}");
    // By the sound, whose every packet is a keyframe.
    whole.seek_before(micros(3.2), Some(SOUND)).unwrap();
    let (stream, time, ..) = rest(&mut whole)[0];
    assert!(stream == SOUND && (2.1..=3.2).contains(&time), "at {time}");
    assert_eq!(again.load(Ordering::Relaxed), 0);
}

#[test]
fn a_seek_outside_of_the_file_goes_to_its_first_or_last_keyframe() {
    let mut whole = film_keeping(0, &Arc::default());
    let all = rest(&mut whole);
    whole.seek_before(micros(-5.0), None).unwrap();
    assert_eq!(rest(&mut whole), all);
    whole.seek_before(micros(60.0), None).unwrap();
    let last = all.iter().rev().find(|is| is.0 == PICTURE && is.2);
    assert_eq!(first_picture(&rest(&mut whole)), *last.unwrap());
    let err = whole.seek_after(micros(60.0)).unwrap_err();
    assert_eq!(err, ffmpeg::Error::Eof);
}

/// As a new seek comes while one reads on.
#[test]
fn a_seek_that_gives_up_leaves_what_it_read_to_the_next() {
    let stop = Arc::new(AtomicBool::new(true));
    let (again, path) = (Arc::new(AtomicUsize::new(0)), film());
    let input = opened(&path).unwrap();
    let keyed = keyed(&input);
    let (counts, stops) = (again.clone(), stop.clone());
    let reopen = move || {
        counts.fetch_add(1, Ordering::Relaxed);
        opened(&path)
    };
    let mut whole = Whole::new(input, reopen, move || stops.load(Ordering::Relaxed), keyed);
    let err = whole.seek_before(micros(3.0), None).unwrap_err();
    assert_eq!(err, ffmpeg::Error::Exit);
    stop.store(false, Ordering::Relaxed);
    whole.seek_before(micros(1.5), None).unwrap();
    let first = rest(&mut whole)[0];
    assert!((0.5..=1.5).contains(&first.1) && first.2, "{first:?}");
    assert_eq!(again.load(Ordering::Relaxed), 0);
}

/// Whether it's gone, or another file is there now, or less of it.
#[test]
fn a_file_that_does_not_open_again_as_it_was_says_so() {
    let film = film();
    let from = film.to_str().unwrap();
    let sound = made::media("whole-sound.mkv", &["-i", from, "-vn", "-c", "copy"]);
    let short = made::media("whole-short.mkv", &["-i", from, "-t", "1", "-c", "copy"]);
    for there in [Path::new("/nowhere.mkv"), &sound, &short] {
        let input = opened(&film).unwrap();
        let keyed = keyed(&input);
        let mut whole = Whole::new(input, || opened(there), || false, keyed);
        whole.max_kept = 0;
        read_to_picture(&mut whole, 3.9);
        assert!(whole.seek_before(micros(2.5), None).is_err(), "{there:?}");
        // It reads on from where it is, to an end.
        rest(&mut whole);
    }
}

#[test]
fn a_file_whose_read_was_given_up_is_opened_again_to_read_on() {
    let film = film();
    let (addr, asked) = http::serve_whole(film.parent().unwrap().to_owned());
    let url = format!("http://{addr}/whole.mkv");
    let given_up = Arc::new(AtomicBool::new(false));
    let open = move |given_up: Arc<AtomicBool>| {
        let stop = move || given_up.load(Ordering::Relaxed);
        Ok(ffmpeg_safe::input_stream(&url, None, stop)?)
    };
    let input = open(given_up.clone()).unwrap();
    assert!(!ffmpeg_safe::can_seek(&input));
    let keyed = keyed(&input);
    let mut whole = Whole::new(input, || open(Arc::default()), || false, keyed);
    given_up.store(true, Ordering::Relaxed);
    // What FFmpeg has of it comes first.
    let err = loop {
        if let Err(err) = whole.read() {
            break err;
        }
    };
    assert_ne!(err, ffmpeg::Error::Eof);
    whole.seek_before(micros(3.2), None).unwrap();
    let first = rest(&mut whole)[0];
    assert!((2.2..=3.2).contains(&first.1) && first.2, "{first:?}");
    assert_eq!(asked.lock().unwrap().len(), 2);
}

/// Bytes that break off where they end.
struct BreaksOff(Cursor<Vec<u8>>);

impl Read for BreaksOff {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        match self.0.read(buffer)? {
            0 => Err(std::io::Error::from_raw_os_error(EIO)),
            read => Ok(read),
        }
    }
}

#[test]
fn a_file_that_broke_off_is_opened_again_for_what_did_not_come() {
    let film = film();
    let all = rest(&mut film_keeping(MAX_KEPT, &Arc::default()));
    let mut half = fs::read(&film).unwrap();
    half.truncate(half.len() / 2);
    let io = StreamIo::from_read(BreaksOff(Cursor::new(half))).unwrap();
    let input = ffmpeg::format::input_from_stream(io, None, None).unwrap();
    let keyed = keyed(&input);
    let mut whole = Whole::new(input, || opened(&film), || false, keyed);
    let mut came = 0;
    let err = loop {
        match whole.read() {
            Ok(_) => came += 1,
            Err(err) => break err,
        }
    };
    assert_eq!(err, ffmpeg::Error::Other { errno: EIO });
    assert!(came < all.len(), "all {came} came");
    // From what is kept to what did not come.
    whole.seek_before(0, None).unwrap();
    assert_eq!(rest(&mut whole), all);
}
