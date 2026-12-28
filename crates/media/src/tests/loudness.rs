use std::collections::HashMap;

use super::*;
use crate::testing::fixture;
use crate::testing::made::{media, media_folder};

/// What these tags say of a file's loudness.
fn said(tags: &[(&str, &str)]) -> Option<f32> {
    let tags: HashMap<&str, &str> = tags.iter().copied().collect();
    tagged(|key| Some((*tags.get(key.to_str().unwrap())?).to_owned()))
}

#[test]
fn tags_say_the_loudness_as_replay_gain_or_r128() {
    let gain = "REPLAYGAIN_TRACK_GAIN";
    for (value, loudness) in [
        ("-6.54 dB", -11.46),
        ("+3.20 dB", -21.2),
        ("-9.1 DB", -8.9),
        ("-9.1", -8.9),
        ("0.00 dB", -18.0),
    ] {
        let said = said(&[(gain, value)]).unwrap();
        assert!((said - loudness).abs() < 1e-4, "{said} for {value}");
    }
    assert_eq!(said(&[("R128_TRACK_GAIN", "-2560")]), Some(-13.0));
    assert_eq!(said(&[("R128_TRACK_GAIN", "256")]), Some(-24.0));
    // An Opus file's own first.
    assert_eq!(
        said(&[(gain, "-6 dB"), ("R128_TRACK_GAIN", "0")]),
        Some(-23.0)
    );
}

#[test]
fn tags_that_make_no_sense_say_nothing() {
    let gain = "REPLAYGAIN_TRACK_GAIN";
    assert_eq!(said(&[]), None);
    for wrong in ["", "loud", "dB", "NaN dB", "inf dB", "-1000 dB", "90 dB"] {
        assert_eq!(said(&[(gain, wrong)]), None, "{wrong}");
    }
    for wrong in ["1.5", "-6 dB", "32767000000", "2147483647"] {
        assert_eq!(said(&[("R128_TRACK_GAIN", wrong)]), None, "{wrong}");
    }
    // The other kind is then still heeded.
    assert_eq!(
        said(&[(gain, "-6 dB"), ("R128_TRACK_GAIN", "loud")]),
        Some(-12.0)
    );
}

/// A sound file of `seconds` of a tone of 1 kHz, `decibels` below full scale,
/// in both channels.
fn tone(name: &str, seconds: u32, decibels: f32) -> std::path::PathBuf {
    let tone = format!(
        "aevalsrc=exprs='{0}*sin(2*PI*1000*t)|{0}*sin(2*PI*1000*t)':s=8000:d={seconds}",
        10.0f32.powf(-decibels / 20.0)
    );
    media(name, &["-f", "lavfi", "-i", &tone])
}

#[test]
fn a_tone_is_as_loud_as_it_should_be_also_in_a_long_file() {
    for (name, seconds) in [("loudness.flac", 10), ("loudness-long.flac", 1000)] {
        let path = tone(name, seconds, 23.0);
        let loudness = measure(&path, 0, &AtomicBool::new(false)).unwrap().unwrap();
        assert!((loudness + 23.0).abs() < 0.2, "{loudness} for {seconds} s");
    }
}

/// A long file is measured all over, not only where it starts.
#[test]
fn a_long_file_is_measured_from_start_to_end() {
    let quiet_first = "aevalsrc=exprs='if(lt(t,500),0.01,0.5)*sin(2*PI*1000*t)':s=8000:d=1000";
    let path = media("loudness-late.flac", &["-f", "lavfi", "-i", quiet_first]);
    let loudness = measure(&path, 0, &AtomicBool::new(false)).unwrap().unwrap();
    // One channel at -6 dB, which stereo has in both at -9 dB each.
    assert!((loudness + 9.0).abs() < 0.3, "{loudness}");
}

/// A long file cut short, whose length says otherwise, is as loud as what's
/// left of it.
#[test]
fn a_long_file_cut_short_is_measured_as_far_as_it_goes() {
    let whole = std::fs::read(tone("loudness-long.flac", 1000, 23.0)).unwrap();
    let path = media_folder().join("loudness-cut.flac");
    std::fs::write(&path, &whole[..whole.len() / 2]).unwrap();
    let loudness = measure(&path, 0, &AtomicBool::new(false)).unwrap().unwrap();
    assert!((loudness + 23.0).abs() < 0.2, "{loudness}");
}

#[test]
fn silence_has_no_loudness() {
    let path = media(
        "loudness-silence.flac",
        &["-f", "lavfi", "-i", "anullsrc=r=8000:cl=stereo:d=2"],
    );
    assert_eq!(measure(&path, 0, &AtomicBool::new(false)).unwrap(), None);
}

#[test]
fn what_cant_be_measured_is_an_error() {
    let going = AtomicBool::new(false);
    assert!(measure(&fixture("clip.mp4"), 0, &going).is_err(), "video");
    assert!(measure(&fixture("nothing.mp4"), 0, &going).is_err());
    let stopped = AtomicBool::new(true);
    assert!(measure(&fixture("tone.m4a"), 0, &stopped).is_err());
}
