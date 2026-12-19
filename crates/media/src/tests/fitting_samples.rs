//! Subtitles fitted to the sound of an episode put in `ignore/`: its own
//! English subtitles, and the same lines timed otherwise, in a file.

use std::sync::atomic::AtomicBool;

use super::*;
use crate::testing::episode::{EPISODE, FRAME_RATE, lines, retimed};
use crate::testing::ignored;

/// Its Japanese sound in stereo, and its English subtitles.
const SOUND: usize = 7;
const SUBTITLES: usize = 14;
/// How near where they should be lines are put.
const WITH_IT: f64 = 0.2;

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
