//! Subtitles synced to the sound of an episode put in `ignore/`.

use gpui::TestAppContext;
use serde_json::json;

use super::tests::{pal, playing, sync, timing};
use super::*;
use crate::media::fitting::samples::{EPISODE, FRAME_RATE, lines, retimed};
use crate::media::tracks::TrackKind;
use crate::testing::ignored;

/// Its Japanese sound in stereo, and its English subtitles, by number.
const SOUND: usize = 7;
const SUBTITLES: usize = 5;

#[gpui::test]
fn syncs_an_episodes_subtitles_put_off_back_to_its_sound(cx: &mut TestAppContext) {
    let Some(episode) = ignored(EPISODE) else {
        return;
    };
    let (block, mut cx) = playing(episode, cx);
    block.update(&mut cx, |view, cx| {
        view.select_track_number(TrackKind::Audio, Some(SOUND), cx);
        view.select_track_number(TrackKind::Subtitle, Some(SUBTITLES), cx);
        view.set_subtitle_delay(3.0, cx);
    });
    let synced = sync(&mut cx, |_| ()).unwrap();
    assert_eq!(synced["speed"], json!(null));
    let delay = synced["delay"].as_f64().unwrap();
    assert!(delay.abs() < 0.2, "{synced}");
    let (speed, shown, note) = timing(&block, &cx);
    assert_eq!((speed, shown), (Speed::AsTimed, delay));
    assert_eq!(
        note,
        Some(format!("Subtitles synced: {}", sync_text(speed, delay)))
    );
}

#[gpui::test]
fn syncs_a_file_of_them_timed_for_25_frames_a_second_to_its_sound(cx: &mut TestAppContext) {
    let Some(episode) = ignored(EPISODE) else {
        return;
    };
    let timed = |time: f64| time * FRAME_RATE / 25.0 + 7.5;
    let file = retimed("syncs_a_file_of_them_timed_for_25", &lines(&episode), timed);
    let (block, mut cx) = playing(episode, cx);
    block.update(&mut cx, |view, cx| {
        view.select_track_number(TrackKind::Audio, Some(SOUND), cx);
        view.add_file(file, TrackKind::Subtitle, cx);
    });
    let added = crate::testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| {
            view.noted().is_some_and(|note| note.starts_with("Added"))
        })
    });
    assert!(added, "the file's added");
    let synced = sync(&mut cx, |_| ()).unwrap();
    assert_eq!(synced["speed"], json!({"from": "25", "to": "23.976"}));
    let (speed, delay, note) = timing(&block, &cx);
    assert_eq!(speed, pal());
    assert!((delay + 7.5 * pal().ratio()).abs() < 0.2, "{synced}");
    assert_eq!(
        note,
        Some(format!(
            "Subtitles synced: 25 → 23.976 fps, {}",
            delay_text(delay)
        ))
    );
}
