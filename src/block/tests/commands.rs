//! What the playback shortcuts do to a block where a file lacks what
//! they'd pick.

use gpui::{Entity, TestAppContext, VisualTestContext};

use crate::block::Block;
use crate::media::tracks::TrackKind;
use crate::testing::{self, fixture};

/// A block playing the fixture `name`, in a window of the test's own.
fn playing(name: &str, cx: &mut TestAppContext) -> (Entity<Block>, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture(name)], cx)
        })
        .unwrap();
    let started = testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    assert!(started, "{name} plays");
    let block = window
        .read_with(&cx, |player_window, _| player_window.players()[0].clone())
        .unwrap();
    (block, cx)
}

/// The track of `kind` `block` plays.
fn picked(block: &Entity<Block>, kind: TrackKind, cx: &VisualTestContext) -> Option<usize> {
    block.read_with(cx, |block, _| {
        block.player().info().and_then(|info| info.selected(kind))
    })
}

#[gpui::test]
fn the_next_sound_in_a_file_without_any_says_so(cx: &mut TestAppContext) {
    let (block, mut cx) = playing("clip-ip.mkv", cx);
    block.update(&mut cx, |block, cx| block.next_track(TrackKind::Audio, cx));
    assert_eq!(
        block.read_with(&cx, |block, _| block.noted()),
        Some("No audio tracks".into())
    );
}

#[gpui::test]
fn no_subtitles_is_a_choice_but_no_sound_isnt(cx: &mut TestAppContext) {
    let (block, mut cx) = playing("clip-languages.mkv", cx);
    let sound = picked(&block, TrackKind::Audio, &cx);
    assert!(sound.is_some());
    let picked_none = block.update(&mut cx, |block, cx| {
        block.select_track_number(TrackKind::Audio, None, cx)
    });
    assert!(!picked_none, "refused");
    assert_eq!(
        picked(&block, TrackKind::Audio, &cx),
        sound,
        "its sound plays on"
    );

    block.update(&mut cx, |block, cx| {
        block.select_track_number(TrackKind::Subtitle, Some(1), cx)
    });
    assert!(picked(&block, TrackKind::Subtitle, &cx).is_some());
    let picked_none = block.update(&mut cx, |block, cx| {
        block.select_track_number(TrackKind::Subtitle, None, cx)
    });
    assert!(picked_none);
    assert_eq!(
        picked(&block, TrackKind::Subtitle, &cx),
        None,
        "subtitles off"
    );
}
