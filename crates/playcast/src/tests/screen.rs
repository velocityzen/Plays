use std::thread;
use std::time::Duration;

use super::*;
use crate::buffer::Decoded;
use crate::testing::playback;

/// Playing on at `rate` from `position` at `now`.
fn moving(position: f64, rate: f64, now: Instant) -> Moving {
    playback(1_000.0, position, rate, now).moving()
}

/// Stereo `frames` long from the `from`th, each sample its own: which of
/// them it is.
fn numbered(from: usize, frames: usize) -> Vec<f32> {
    (from..from + frames)
        .flat_map(|frame| [frame as f32, -(frame as f32)])
        .collect()
}

fn picture(time: f64) -> Picture {
    Picture {
        time,
        version: None,
        width: 2,
        height: 2,
        bgra: vec![0; 16],
        light: Light::Sdr,
    }
}

/// Sound at `rate`, `frames` long, each sample `value`.
fn sound(time: f64, rate: u32, frames: usize, value: f32) -> Sound {
    Sound {
        time,
        rate,
        samples: vec![value; frames * 2],
    }
}

fn shown(screen: &Screen, clock: f64) -> Option<f64> {
    screen.advance_to(clock).map(|frame| frame.time)
}

/// The picture shown is the last at or before where it plays; the first
/// since a seek shows at once, and the last holds.
#[test]
fn the_picture_shown_is_the_one_of_the_moment() {
    let screen = Screen::new(Buffer::new());
    assert_eq!(shown(&screen, 0.0), None);
    let mut out = screen.out(0);
    for time in [1.0, 1.04, 1.08] {
        assert!(out.picture(picture(time)));
    }
    assert_eq!(shown(&screen, 0.0), Some(1.0));
    assert_eq!(shown(&screen, 1.05), Some(1.04));
    assert_eq!(shown(&screen, 1.06), Some(1.04));
    // It doesn't go back.
    assert_eq!(shown(&screen, 1.0), Some(1.04));
    assert_eq!(shown(&screen, 9.0), Some(1.08));
    assert_eq!(shown(&screen, 10.0), Some(1.08));
}

/// What's decoded before a seek is let go of, and what's decoded for it
/// after is refused; then pictures come for the seek.
#[test]
fn a_seek_lets_go_of_what_was_decoded() {
    let buffer = Buffer::new();
    let screen = Screen::new(Arc::clone(&buffer));
    let mut before = screen.out(0);
    assert!(before.picture(picture(1.0)));
    assert!(before.sound(sound(1.0, 1000, 10, 0.5)));
    assert_eq!(shown(&screen, 1.0), Some(1.0));
    buffer.seek(30.0);
    assert!(!before.picture(picture(1.04)));
    assert!(!before.sound(sound(1.01, 1000, 10, 0.5)));
    screen.reset_for_seek(1);
    assert_eq!(shown(&screen, 30.0), None);
    let mut after = screen.out(1);
    assert!(after.picture(picture(30.0)));
    assert_eq!(shown(&screen, 30.0), Some(30.0));
    // A stop refuses all.
    buffer.stop();
    assert!(!after.picture(picture(30.04)));
}

/// The speaker plays the sound from where it plays: silence where none
/// is, and none while it doesn't play. What's heard is the clock.
#[test]
fn sound_is_played_from_where_it_plays() {
    let screen = Screen::new(Buffer::new());
    let mut out = screen.out(0);
    // At 1000 a second: 1.0–1.1, a gap, then 1.2–1.3.
    assert!(out.sound(sound(0.5, 1000, 100, 0.1)));
    assert!(out.sound(sound(1.0, 1000, 100, 0.5)));
    assert!(out.sound(sound(1.2, 1000, 100, 0.25)));
    let now = Instant::now();
    let mut heard = vec![1.0; 600];
    screen.fill(&mut heard, 1000, 0.05, now);
    assert!(heard.iter().all(|&sample| sample == 0.0));
    screen.go_on(now, moving(1.5, 0.0, now));
    assert_eq!(screen.clock(now), 1.5);
    screen.go_on(now, moving(1.0, 1.0, now));
    screen.fill(&mut heard, 1000, 0.05, now);
    assert!(heard[..200].iter().all(|&sample| sample == 0.5));
    assert!(heard[200..400].iter().all(|&sample| sample == 0.0));
    assert!(heard[400..].iter().all(|&sample| sample == 0.25));
    // What's heard at `now` started 0.05 s before.
    let later = now + Duration::from_millis(100);
    assert!((screen.clock(later) - 1.05).abs() < 1e-9);
    // It's played; none is left.
    screen.fill(&mut heard, 1000, 0.05, later);
    assert!(heard.iter().all(|&sample| sample == 0.0));
    assert!((screen.clock(later) - 1.1).abs() < 1e-9);
    // Paused, it plays none.
    assert!(out.sound(sound(1.3, 1000, 100, 0.5)));
    screen.go_on(later, moving(1.3, 0.0, later));
    screen.fill(&mut heard, 1000, 0.05, later);
    assert!(heard.iter().all(|&sample| sample == 0.0));
}

/// Sound that strays from where its player says it plays goes there.
#[test]
fn sound_that_strays_goes_where_it_plays() {
    let screen = Screen::new(Buffer::new());
    let mut out = screen.out(0);
    assert!(out.sound(sound(0.0, 1000, 5000, 0.5)));
    let now = Instant::now();
    screen.go_on(now, moving(1.0, 1.0, now));
    let mut heard = vec![0.0; 200];
    screen.fill(&mut heard, 1000, 0.0, now);
    assert!((screen.clock(now) - 1.0).abs() < 1e-9);
    // Near where it plays: left as it is.
    screen.go_on(now, moving(1.15, 1.0, now));
    screen.fill(&mut heard, 1000, 0.0, now);
    assert!((screen.clock(now) - 1.1).abs() < 1e-9);
    // Far from it: there.
    screen.go_on(now, moving(3.0, 1.0, now));
    screen.fill(&mut heard, 1000, 0.0, now);
    assert!((screen.clock(now) - 3.0).abs() < 1e-9);
}

/// Sound heard late, as a wireless headset plays it, plays whole: how late
/// isn't taken for straying. The picture is that of what's heard.
#[test]
fn sound_heard_late_does_not_stray() {
    for latency in [0.19, 0.25, 0.5, 2.0] {
        let screen = Screen::new(Buffer::new());
        let mut out = screen.out(0);
        assert!(out.sound(Sound {
            time: 0.0,
            rate: 1000,
            samples: numbered(0, 5000),
        }));
        let start = Instant::now();
        screen.go_on(start, moving(0.0, 1.0, start));
        let mut played = Vec::new();
        for block in 0..100_u32 {
            let now = start + Duration::from_millis(20) * block;
            // Its player's turns come between, and its clock is a little
            // on from the speaker's.
            let position = f64::from(block) * 0.02 + if block > 0 { 0.03 } else { 0.0 };
            screen.go_on(now, moving(position, 1.0, now));
            let mut heard = vec![0.0; 40];
            screen.fill(&mut heard, 1000, latency, now);
            played.extend(heard);
            let clock = f64::from(block) * 0.02 - latency;
            assert!((screen.clock(now) - clock).abs() < 1e-6, "{latency} s late");
        }
        assert_eq!(played, numbered(0, 2000), "{latency} s late");
    }
}

/// Sound whose times are rounded to a millisecond, as Matroska's are,
/// plays whole: no silence between a frame and the next, nor any of it
/// cut.
#[test]
fn sound_whose_times_are_rounded_plays_whole() {
    // DTS's frames, AAC's and AC-3's.
    for frame in [512, 1024, 1536] {
        let screen = Screen::new(Buffer::new());
        let mut out = screen.out(0);
        for at in 0..100 {
            let time = (at * frame) as f64 / 48_000.0;
            assert!(out.sound(Sound {
                time: (time * 1000.0).round() / 1000.0,
                rate: 48_000,
                samples: numbered(at * frame, frame),
            }));
        }
        let start = Instant::now();
        screen.go_on(start, moving(0.0, 1.0, start));
        let mut played = Vec::new();
        while played.len() < 100 * frame * 2 {
            let at = played.len() as f64 / 2.0 / 48_000.0;
            let now = start + Duration::from_secs_f64(at);
            let mut heard = vec![0.0; 470 * 2];
            screen.fill(&mut heard, 48_000, 0.01, now);
            played.extend(heard);
        }
        played.truncate(100 * frame * 2);
        assert!(
            played == numbered(0, 100 * frame),
            "frames of {frame} play whole"
        );
    }
}

/// A gap in the sound longer than rounding makes is silence as long as it
/// is, and what plays over what came before is cut to where that ends.
#[test]
fn sound_apart_or_over_each_other_plays_at_its_time() {
    let screen = Screen::new(Buffer::new());
    let mut out = screen.out(0);
    for (time, from) in [(0.0, 0), (0.12, 120), (0.2, 200)] {
        assert!(out.sound(Sound {
            time,
            rate: 1000,
            samples: numbered(from, 100),
        }));
    }
    let now = Instant::now();
    screen.go_on(now, moving(0.0, 1.0, now));
    let mut heard = vec![1.0; 600];
    screen.fill(&mut heard, 1000, 0.0, now);
    let wanted = [
        numbered(0, 100),
        vec![0.0; 40],
        // To 0.22, over the last's start.
        numbered(120, 180),
    ];
    assert_eq!(heard, wanted.concat());
}

/// Playing on with no window drawing it, it lets go of what's behind, and
/// decoding goes on; paused, it keeps what it has.
#[test]
fn it_goes_on_with_nothing_drawing_it() {
    let screen = Screen::new(Buffer::new());
    let mut out = screen.out(0);
    for index in 0..MAX_PICTURES {
        assert!(out.picture(picture(index as f64 * 0.04)));
    }
    assert!(out.sound(sound(0.0, 1000, 1000, 0.5)));
    drop(out);
    let now = Instant::now();
    screen.go_on(now, moving(0.0, 0.0, now));
    assert_eq!(screen.held(), (MAX_PICTURES, 1));
    let last = {
        let screen = Arc::clone(&screen);
        thread::spawn(move || screen.out(0).picture(picture(1.2)))
    };
    assert_eq!(screen.wait_until_full(), (MAX_PICTURES, 1));
    screen.go_on(now, moving(1.0, 1.0, now));
    assert!(last.join().unwrap());
    // From 1.0 s to 1.2 s.
    assert_eq!(screen.held(), (6, 1));
    // More than a second behind.
    screen.go_on(now, moving(2.5, 1.0, now));
    assert_eq!(screen.held(), (1, 0), "the last holds");
}

/// Its buffer is told how far it's decoded once it can play from there:
/// with a picture, where there are any, or with enough sound where that's
/// all that comes.
#[test]
fn what_can_be_played_is_told() {
    use crate::decode::VideoStream;

    let video = || Streams {
        video: Some(VideoStream {
            codec: "h264".into(),
            size: None,
            frame_rate: None,
        }),
        sound: None,
    };
    let started = |streams: Streams| {
        let buffer = Buffer::new();
        buffer.set_decodes(true);
        let screen = Screen::new(Arc::clone(&buffer));
        screen.out(0).streams(streams);
        assert_eq!(buffer.decoded(), Decoded::Nothing);
        (buffer, screen)
    };
    let time = |buffer: &Buffer| match buffer.decoded() {
        Decoded::To(place) => Some(place.time),
        Decoded::Nothing | Decoded::Unknown => None,
    };
    // Sound alone plays as it comes.
    let (buffer, screen) = started(Streams::default());
    assert!(screen.out(0).sound(sound(0.0, 1000, 100, 0.5)));
    assert_eq!(time(&buffer), Some(0.1));

    let (buffer, screen) = started(video());
    assert!(screen.out(0).sound(sound(0.0, 1000, 100, 0.5)));
    assert_eq!(time(&buffer), None, "its picture isn't there");
    assert!(screen.out(0).picture(picture(0.0)));
    assert_eq!(time(&buffer), Some(0.0));
    // A picture before the sound that's there takes it no way back.
    assert!(screen.out(0).sound(sound(0.1, 1000, 400, 0.5)));
    assert!(screen.out(0).picture(picture(0.04)));
    assert_eq!(time(&buffer), Some(0.5));

    // Its only picture, a song's cover, was before where it plays from.
    let (buffer, screen) = started(video());
    for at in 0..9 {
        assert!(
            screen
                .out(0)
                .sound(sound(f64::from(at) / 10.0, 1000, 100, 0.5))
        );
        assert_eq!(time(&buffer), None);
    }
    assert!(screen.out(0).sound(sound(0.9, 1000, 100, 0.5)));
    assert_eq!(time(&buffer), Some(1.0));
}

/// Sound at another rate than the speaker's isn't played.
#[test]
fn sound_at_another_rate_is_not_played() {
    let screen = Screen::new(Buffer::new());
    assert!(screen.out(0).sound(sound(0.0, 44_100, 100, 0.5)));
    let now = Instant::now();
    screen.go_on(now, moving(0.0, 1.0, now));
    let mut heard = vec![1.0; 20];
    screen.fill(&mut heard, 48_000, 0.0, now);
    assert!(heard.iter().all(|&sample| sample == 0.0));
}

/// The decoder waits for room once it holds as many pictures, or as
/// much sound, as it keeps, till one's shown or played, or till it's
/// stopped.
#[test]
fn decoding_waits_for_room() {
    // Full, but for the last.
    let full = || {
        let buffer = Buffer::new();
        let screen = Screen::new(Arc::clone(&buffer));
        let mut out = screen.out(0);
        assert!((0..MAX_PICTURES).all(|index| out.picture(picture(index as f64))));
        drop(out);
        let last = {
            let screen = Arc::clone(&screen);
            thread::spawn(move || screen.out(0).picture(picture(MAX_PICTURES as f64)))
        };
        (buffer, screen, last)
    };
    let (_buffer, screen, last) = full();
    assert_eq!(screen.wait_until_full(), (MAX_PICTURES, 0));
    // Shown far on, it makes room for the last.
    assert_eq!(shown(&screen, 100.0), Some(MAX_PICTURES as f64 - 1.0));
    assert!(last.join().unwrap());
    assert_eq!(shown(&screen, 100.0), Some(MAX_PICTURES as f64));

    let (buffer, screen, last) = full();
    assert_eq!(screen.wait_until_full(), (MAX_PICTURES, 0));
    buffer.stop();
    assert!(!last.join().unwrap());

    // Sound of a second each, as much as it keeps.
    let screen = Screen::new(Buffer::new());
    let held = MAX_SOUND_SECONDS as usize;
    let mut out = screen.out(0);
    for at in 0..held {
        assert!(out.sound(sound(at as f64, 1000, 1000, 0.5)));
    }
    drop(out);
    let last = {
        let screen = Arc::clone(&screen);
        thread::spawn(move || screen.out(0).sound(sound(held as f64, 1000, 1000, 0.5)))
    };
    assert_eq!(screen.wait_until_full(), (0, held));
    // Played, it makes room.
    let now = Instant::now();
    screen.go_on(now, moving(0.0, 1.0, now));
    let mut heard = vec![0.0; 2000];
    screen.fill(&mut heard, 1000, 0.0, now);
    assert!(last.join().unwrap());
}

/// Where no speaker plays the sound, what's a second behind the picture
/// shown is let go of, so decoding goes on.
#[test]
fn sound_no_speaker_plays_is_let_go_of() {
    let screen = Screen::new(Buffer::new());
    let mut out = screen.out(0);
    for at in 0..4 {
        assert!(out.sound(sound(f64::from(at), 1000, 1000, 0.5)));
        assert!(out.picture(picture(f64::from(at))));
    }
    assert_eq!(screen.held(), (4, 4));
    // Ends at 1 s and 2 s: more than a second behind 3.5 s.
    assert_eq!(shown(&screen, 3.5), Some(3.0));
    assert_eq!(screen.held(), (1, 2));
    // Played by a speaker, it's kept for it.
    let screen = Screen::new(Buffer::new());
    assert!(screen.out(0).sound(sound(0.0, 1000, 1000, 0.5)));
    let now = Instant::now();
    screen.go_on(now, moving(0.0, 1.0, now));
    screen.fill(&mut [0.0; 2], 1000, 0.0, now);
    assert_eq!(shown(&screen, 10.0), None);
    assert_eq!(screen.held(), (0, 1));
}

/// A picture let go of, never shown, as it came too late, is counted as
/// dropped; one shown isn't, nor what a seek lets go of.
#[test]
fn pictures_that_come_too_late_are_dropped() {
    let buffer = Buffer::new();
    let screen = Screen::new(Arc::clone(&buffer));
    let mut out = screen.out(0);
    for index in 0..10 {
        assert!(out.picture(picture(f64::from(index))));
    }
    drop(out);
    assert_eq!(shown(&screen, 0.0), Some(0.0));
    assert_eq!(shown(&screen, 1.0), Some(1.0));
    assert_eq!(screen.dropped(), 0, "each shown");
    // 2, 3 and 4 never shown.
    assert_eq!(shown(&screen, 5.5), Some(5.0));
    assert_eq!(screen.dropped(), 3);
    assert_eq!(shown(&screen, 5.9), Some(5.0));
    assert_eq!(screen.dropped(), 3);
    buffer.seek(20.0);
    screen.reset_for_seek(1);
    assert_eq!(screen.dropped(), 3, "none for a seek");
    let mut out = screen.out(1);
    for index in 20..23 {
        assert!(out.picture(picture(f64::from(index))));
    }
    drop(out);
    // The first since the seek shows till its time; then 21 is skipped.
    assert_eq!(shown(&screen, 0.0), Some(20.0));
    assert_eq!(shown(&screen, 22.0), Some(22.0));
    assert_eq!(screen.dropped(), 4);
}

/// What its player lets go of as no window draws it isn't dropped; while
/// one does, it is.
#[test]
fn pictures_no_window_draws_are_not_dropped() {
    let screen = Screen::new(Buffer::new());
    let mut out = screen.out(0);
    for index in 0..20 {
        assert!(out.picture(picture(f64::from(index) / 25.0)));
    }
    drop(out);
    let now = Instant::now();
    screen.go_on(now, moving(0.2, 1.0, now));
    assert_eq!((screen.held().0, screen.dropped()), (15, 0), "never drawn");
    assert_eq!(shown(&screen, 0.2), Some(0.2));
    // Its window was held up a moment: 0.24 is never shown.
    screen.go_on(now, moving(0.3, 1.0, now));
    assert_eq!((screen.held().0, screen.dropped()), (13, 1));
    // Covered since.
    screen.go_on(now, moving(0.6, 1.0, now));
    assert_eq!((screen.held().0, screen.dropped()), (5, 1));
}

/// The version playing is that of the picture shown; what's decoded is
/// as the decoder says.
#[test]
fn the_version_playing_and_what_is_decoded_are_kept() {
    use crate::decode::{SoundStream, Streams};

    let screen = Screen::new(Buffer::new());
    assert_eq!(screen.playing(), None);
    assert_eq!(screen.streams(), Streams::default());
    let mut out = screen.out(0);
    for (time, version) in [(0.0, 0), (1.0, 2)] {
        let mut picture = picture(time);
        picture.version = Some(version);
        assert!(out.picture(picture));
    }
    let streams = Streams {
        video: None,
        sound: Some(SoundStream {
            codec: "eac3".into(),
            channels: 6,
            rate: 48_000,
        }),
    };
    out.streams(streams.clone());
    drop(out);
    assert_eq!(screen.streams(), streams);
    assert_eq!(screen.playing(), None, "none shown yet");
    shown(&screen, 0.5);
    assert_eq!(screen.playing(), Some(0));
    shown(&screen, 1.0);
    assert_eq!(screen.playing(), Some(2));
}
