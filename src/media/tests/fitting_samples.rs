//! Subtitles fitted to the sound of an episode put in `ignore/`: its own
//! English subtitles, and the same lines timed otherwise, in a file.

use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use super::*;
use crate::media::external;
use crate::testing::ignored;

pub(crate) const EPISODE: &str = "Neon Genesis Evangelion 01.mkv";
/// Its Japanese sound in stereo, and its English subtitles.
const SOUND: usize = 7;
const SUBTITLES: usize = 14;
pub(crate) const FRAME_RATE: f64 = 24000.0 / 1001.0;
/// How near where they should be lines are put.
const WITH_IT: f64 = 0.2;

/// The episode's English subtitles, each its start and end.
pub(crate) fn lines(episode: &Path) -> Vec<(f64, f64)> {
    let video = external::Video::default();
    let stop = AtomicBool::new(false);
    external::lines((episode, SUBTITLES), &video, 0.0, &stop).unwrap()
}

/// A subtitle file in a folder of `test`'s of `lines` with each time
/// `time` turns it to.
pub(crate) fn retimed(test: &str, lines: &[(f64, f64)], time: impl Fn(f64) -> f64) -> PathBuf {
    let stamp = |seconds: f64| {
        let millis = (seconds * 1000.0).round() as i64;
        let (hours, minutes) = (millis / 3_600_000, millis / 60_000 % 60);
        let (seconds, millis) = (millis / 1000 % 60, millis % 1000);
        format!("{hours:02}:{minutes:02}:{seconds:02},{millis:03}")
    };
    let mut srt = String::new();
    for (at, &(start, end)) in lines.iter().enumerate() {
        let (start, end) = (stamp(time(start)), stamp(time(end)));
        write!(srt, "{}\n{start} --> {end}\nLine {at}\n\n", at + 1).unwrap();
    }
    let folder = crate::files::test_folder(test);
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("retimed.srt");
    fs::write(&path, srt).unwrap();
    path
}

fn synced(episode: &Path, subtitles: (&Path, usize)) -> Result<Fit, Unfit> {
    let stop = AtomicBool::new(false);
    let (path, stream) = subtitles;
    sync(
        (episode, SOUND, 0.0),
        (path, stream, 0.0),
        Some(FRAME_RATE),
        &stop,
    )
    .unwrap()
}

#[test]
fn leaves_an_episodes_own_subtitles_as_they_are() {
    let Some(episode) = ignored(EPISODE) else {
        return;
    };
    let fit = synced(&episode, (&episode, SUBTITLES)).unwrap();
    assert_eq!(fit.speed, Speed::AsTimed);
    assert!(fit.offset.abs() < WITH_IT, "{fit:?}");
}

#[test]
fn fits_them_timed_for_25_frames_a_second_and_cut_to_start_later() {
    let Some(episode) = ignored(EPISODE) else {
        return;
    };
    let lines = lines(&episode);
    let timed = |time: f64| time * FRAME_RATE / 25.0 + 7.5;
    let file = retimed("fits_them_timed_for_25", &lines, timed);
    let fit = synced(&episode, (&file, 0)).unwrap();
    assert!(
        matches!(
            fit.speed,
            Speed::Rates {
                from: "25",
                to: "23.976",
                ..
            }
        ),
        "{fit:?}"
    );
    for &(start, _) in &lines {
        let placed = fit.place(timed(start));
        assert!(
            (placed - start).abs() < WITH_IT,
            "{start} at {placed}: {fit:?}"
        );
    }
}

#[test]
fn turns_down_them_further_off_than_a_delay_goes() {
    let Some(episode) = ignored(EPISODE) else {
        return;
    };
    let file = retimed("turns_down_them_further_off", &lines(&episode), |time| {
        time + 2.0 * MAX_SUBTITLE_DELAY
    });
    assert_eq!(synced(&episode, (&file, 0)), Err(Unfit::NoMatch));
}

#[test]
fn turns_down_too_few_of_their_lines_without_hearing_the_sound() {
    let Some(episode) = ignored(EPISODE) else {
        return;
    };
    let lines = lines(&episode);
    let file = retimed("turns_down_too_few", &lines[..FEWEST_LINES - 1], |time| {
        time
    });
    let stop = AtomicBool::new(false);
    // Not its sound, which would fail.
    let none = (Path::new("/nowhere/at/all.mkv"), 0, 0.0);
    let fit = sync(none, (&file, 0, 0.0), None, &stop).unwrap();
    assert_eq!(fit, Err(Unfit::FewLines));
}
