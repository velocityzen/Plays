use gpui::{Entity, TestAppContext, VisualTestContext};

use crate::block::Block;
use crate::player_window::PlayerWindowHandle;
use crate::testing::{self, errors_logged, fixture, keep_errors, painted, view_of, wait_until};

/// `files` opened in `window`, each in a block of its own, playing.
fn open<const N: usize>(
    window: PlayerWindowHandle,
    cx: &mut VisualTestContext,
    files: [&str; N],
) -> [Entity<Block>; N] {
    let paths = files.iter().map(|file| fixture(file)).collect();
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx);
        })
        .unwrap();
    let started = wait_until(cx, |cx| testing::all_started(window, N, cx));
    assert!(started, "{files:?} play");
    let blocks = window
        .read_with(cx, |player_window, _| player_window.players())
        .unwrap();
    blocks.try_into().unwrap()
}

fn shows(cx: &mut VisualTestContext, text: &str) -> bool {
    painted(cx).iter().any(|(line, _)| line == text)
}

/// What a block whose playback panicked says, as its error.
const WHY: &str = "it couldn't be drawn: the test broke it";

/// That `broken` has stopped and says why, once, and `other` plays on;
/// and Plays goes on: another file opened in `broken` plays and draws.
fn broken_alone(broken: &Entity<Block>, other: &Entity<Block>, cx: &mut VisualTestContext) {
    assert!(shows(cx, "Can't play this file"));
    assert!(shows(cx, WHY));
    broken.read_with(cx, |block, _| {
        assert_eq!(block.player().error().as_deref(), Some(WHY));
        assert!(!block.player().is_playing());
    });
    other.read_with(cx, |block, _| {
        assert!(block.player().error().is_none() && block.player().is_playing());
    });
    assert_eq!(errors_logged(), [format!("clip.mp4: {WHY}")]);

    broken.update(cx, |block, cx| {
        block.panic_while_ticking = None;
        block.play_instead(fixture("clip-ip.mkv"), cx);
    });
    let opened = wait_until(cx, |cx| {
        broken.read_with(cx, |block, _| block.player().is_known())
    });
    assert!(opened, "the other file opens");
    assert!(shows(cx, "clip-ip.mkv"), "in its header");
    assert!(broken.read_with(cx, |block, _| block.player().error().is_none()));
}

/// A block whose playback panics as it's drawn, as it takes what playback
/// has for the frame, stops and says why, while the others play on; Plays
/// goes on. It isn't ticked again, drawn or not.
#[gpui::test]
fn a_block_whose_playback_panics_as_its_drawn_stops_and_says_why(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let [broken, other] = open(window, &mut cx, ["clip.mp4", "tone.m4a"]);
    keep_errors();
    broken.update(&mut cx, |block, _| {
        block.panic_while_ticking = Some("the test broke it");
    });
    assert!(shows(&mut cx, WHY));
    testing::tick(window, &mut cx);
    broken_alone(&broken, &other, &mut cx);
}

/// So does one whose playback panics as it's kept moving while its window
/// doesn't draw.
#[gpui::test]
fn a_block_whose_playback_panics_while_its_window_doesnt_draw_stops_and_says_why(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    let [broken, other] = open(window, &mut cx, ["clip.mp4", "tone.m4a"]);
    keep_errors();
    broken.update(&mut cx, |block, _| {
        block.panic_while_ticking = Some("the test broke it");
    });
    let view = view_of(window, &broken, &cx);
    for _ in 0..2 {
        view.update(&mut cx, |view, cx| view.background_tick(cx));
    }
    broken_alone(&broken, &other, &mut cx);
}
