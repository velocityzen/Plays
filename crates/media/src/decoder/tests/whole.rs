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
    let all = rest(&mut film_keeping(MAX_KEPT, &Arc::default()));
    assert_eq!(rest(&mut whole), all);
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

/// The first `share` of the file at `path`, from 0 to 1, after which it
/// breaks off.
fn broken_off(path: &Path, share: f64) -> anyhow::Result<Input> {
    let mut bytes = fs::read(path)?;
    bytes.truncate((bytes.len() as f64 * share) as usize);
    let io = StreamIo::from_read(BreaksOff(Cursor::new(bytes)))?;
    Ok(ffmpeg::format::input_from_stream(io, None, None)?)
}

/// The film in the formats that servers send most, each with what cuts the
/// last packet short in its own way.
fn films() -> [PathBuf; 3] {
    let stream = stream_media().join("stream.ts");
    let args = ["-i", stream.to_str().unwrap(), "-c", "copy"];
    let front = [&args[..], &["-movflags", "+faststart"]].concat();
    [film(), made::media("whole.mp4", &front), stream]
}

/// A packet's stream, time, whether it's a keyframe, and its data.
type Data = (usize, Option<i64>, bool, Vec<u8>);

/// All that `feed` still reads, and the error it ends with.
fn data(feed: &mut impl Feed) -> (Vec<Data>, ffmpeg::Error) {
    let mut read = Vec::new();
    loop {
        match feed.read() {
            Ok(packet) => read.push((
                packet.stream(),
                packet.dts(),
                packet.is_key(),
                packet.data().unwrap_or_default().to_vec(),
            )),
            Err(err) => return (read, err),
        }
    }
}

#[test]
fn a_file_that_breaks_off_is_read_on_in_opened_again() {
    for film in films() {
        let input = opened(&film).unwrap();
        let streams = keyed(&input);
        let whole = data(&mut Whole::new(input, || opened(&film), || false, streams));
        // Further each time, and more times than it's tried with no more.
        let shares = [0.4, 0.5, 0.6, 0.7, 0.8, 1.0];
        // A packet at a time, then all at once for a seek.
        for sought in [false, true] {
            let again = AtomicUsize::new(0);
            let input = broken_off(&film, 0.3).unwrap();
            let streams = keyed(&input);
            let reopen = || match shares[again.fetch_add(1, Ordering::Relaxed)] {
                1.0 => opened(&film),
                share => broken_off(&film, share),
            };
            let mut broken = Whole::new(input, reopen, || false, streams);
            if sought {
                broken.seek_before(micros(60.0), None).unwrap();
                let from = data(&mut broken);
                assert!(!from.0.is_empty() && whole.0.ends_with(&from.0));
            } else {
                broken.max_kept = 0;
                assert!(data(&mut broken) == whole, "{film:?}");
            }
            assert_eq!(again.load(Ordering::Relaxed), shares.len(), "{film:?}");
        }
    }
}

#[test]
fn a_file_that_breaks_off_at_the_same_place_each_time_ends_there() {
    let film = film();
    let all = rest(&mut film_keeping(MAX_KEPT, &Arc::default()));
    let again = AtomicUsize::new(0);
    let input = broken_off(&film, 0.5).unwrap();
    let streams = keyed(&input);
    let reopen = || {
        again.fetch_add(1, Ordering::Relaxed);
        broken_off(&film, 0.5)
    };
    let mut broken = Whole::new(input, reopen, || false, streams);
    broken.tries = [Duration::ZERO; 3];
    for times in 1..=2 {
        let (read, err) = data(&mut broken);
        assert_eq!(err, ffmpeg::Error::Other { errno: EIO });
        assert!((all.len() / 4..all.len()).contains(&read.len()));
        assert_eq!(again.load(Ordering::Relaxed), 3 * times);
        // Played again, it's tried again.
        broken.seek_before(0, None).unwrap();
    }
    // Past where it breaks off.
    let err = broken.seek_before(micros(3.2), None).unwrap_err();
    assert_eq!(err, ffmpeg::Error::Other { errno: EIO });
}

#[test]
fn a_file_that_broke_off_is_read_on_in_once_its_server_is_back() {
    let film = film();
    let all = rest(&mut film_keeping(MAX_KEPT, &Arc::default()));
    let again = AtomicUsize::new(0);
    let input = broken_off(&film, 0.5).unwrap();
    let streams = keyed(&input);
    let reopen = || match again.fetch_add(1, Ordering::Relaxed) {
        0 | 1 => opened(Path::new("/nowhere.mkv")),
        _ => opened(&film),
    };
    let mut broken = Whole::new(input, reopen, || false, streams);
    broken.tries = [Duration::ZERO; 3];
    // What did not come yet.
    broken.seek_before(micros(3.2), None).unwrap();
    let from = rest(&mut broken);
    assert!(all.ends_with(&from));
    assert!(
        (2.2..=3.2).contains(&from[0].1) && from[0].2,
        "{:?}",
        from[0]
    );
    assert_eq!(again.load(Ordering::Relaxed), 3);
}

/// As a seek comes, or the player goes away.
#[test]
fn a_file_that_broke_off_is_not_waited_for_once_told_to_stop() {
    let film = film();
    let all = rest(&mut film_keeping(MAX_KEPT, &Arc::default()));
    let input = broken_off(&film, 0.5).unwrap();
    let streams = keyed(&input);
    // Asked a few times, it's told to.
    let asked = AtomicUsize::new(0);
    let stop = || asked.fetch_add(1, Ordering::Relaxed) > 5;
    let mut broken = Whole::new(input, || opened(&film), stop, streams);
    // It would wait for as long as the test runs.
    broken.tries = [Duration::MAX; 3];
    let (read, err) = data(&mut broken);
    assert_eq!(err, ffmpeg::Error::Exit);
    assert!(read.len() < all.len());
    // What is kept needs no server.
    broken.seek_before(0, None).unwrap();
    assert_eq!(is(&broken.read().unwrap()), all[0]);
}

#[test]
fn a_file_told_to_stop_as_it_is_read_on_in_again_goes_on_from_where_it_was() {
    let film = film();
    let all = rest(&mut film_keeping(MAX_KEPT, &Arc::default()));
    let input = broken_off(&film, 0.5).unwrap();
    let streams = keyed(&input);
    // Once, some packets into the file opened again.
    let asked = AtomicUsize::new(0);
    let stop = || asked.fetch_add(1, Ordering::Relaxed) == 20;
    let mut broken = Whole::new(input, || opened(&film), stop, streams);
    let mut read = Vec::new();
    let err = loop {
        match broken.read() {
            Ok(packet) => read.push(is(&packet)),
            Err(err) => break err,
        }
    };
    assert_eq!(err, ffmpeg::Error::Exit);
    assert!((1..read.len()).contains(&broken.end()), "it reads on");
    read.extend(rest(&mut broken));
    assert_eq!(read, all);
}
