//! What a block draws, in a window of the test's own.

use std::f32::consts::PI;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    Background, Entity, ImageId, Modifiers, MouseButton, MouseDownEvent, MouseExitEvent,
    MouseUpEvent, Pixels, Point, RenderImage, TestAppContext, VisualTestContext, point, px,
};

use crate::api::{self, Invocation};
use crate::block::{Block, BlockView};
use crate::player_window::PlayerWindowHandle;
use crate::settings::{
    BlockFocus, ControlsVisibility, PanelLook, Save, Settings, SeveralFiles, VideoFit,
};
use crate::testing::{
    self, A_MOMENT, QUICKLY, SLOWLY, fade_over, find, finish_quick_fades, fixture, hover,
    opacity_at, shows,
};
use crate::time::Seconds;
use media::Source;
use media::testing::{http, stream_media};
use ui::double_click;
use ui::theme::Theme;
use ui::theme::layout::WINDOW_SIZE;
use ui::theme::motion::{COVER_TURN, MOUSE_IDLE};

/// Parts of the header and of the controls.
const BARS: [&str; 4] = ["block-title", "maximize", "seek", "volume"];
const NONE: [&str; 0] = [];

/// Those of `BARS` drawn.
fn drawn(cx: &mut VisualTestContext) -> Vec<&'static str> {
    BARS.into_iter().filter(|bar| shows(cx, bar)).collect()
}

fn move_to(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked();
}

/// The mouse resting long enough to count as gone.
fn rest(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(MOUSE_IDLE * 2);
    cx.run_until_parked();
}

fn mouse_out(cx: &mut VisualTestContext) {
    cx.simulate_event(MouseExitEvent {
        position: point(px(-4.), px(-4.)),
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    cx.run_until_parked();
}

/// A window playing clip.mp4, its panels Glass.
fn playing(cx: &mut TestAppContext) -> (PlayerWindowHandle, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.panels = PanelLook::Glass));
    (window, cx)
}

/// The block that opens `file`, a fixture, once it has its first picture.
fn open_in(
    window: PlayerWindowHandle,
    file: &str,
    cx: &mut VisualTestContext,
) -> Entity<crate::block::Block> {
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture(file)], cx)
        })
        .unwrap();
    testing::wait_until_caught_up(cx, testing::STEP);
    window
        .read_with(cx, |player_window, _| player_window.all_blocks()[0].clone())
        .unwrap()
}

/// Pause the window's first block, as its keys do, the mouse where it is.
fn pause(window: PlayerWindowHandle, cx: &mut VisualTestContext) {
    let block = window
        .read_with(cx, |player_window, _| player_window.all_blocks()[0].clone())
        .unwrap();
    let name = block.read_with(cx, |block, _| block.id().to_string());
    TestAppContext::update(cx, |cx| {
        api::run(Invocation::new("block.playback.pause").on_block(name), cx)
    })
    .unwrap();
    cx.run_until_parked();
    assert!(
        !block.read_with(cx, |block, _| block.is_playing()),
        "paused"
    );
}

/// How far in the controls are: their panel's opacity under the seek bar,
/// none where it isn't drawn.
fn controls_in(cx: &mut VisualTestContext) -> f32 {
    if !shows(cx, "seek") {
        return 0.;
    }
    let seek = find(cx, "seek").center();
    opacity_at(cx, seek)
}

/// On its way: more than gone, but not yet much in (or not much gone).
fn partway(opacity: f32) -> bool {
    opacity > 0. && opacity < 0.1
}

#[gpui::test]
fn a_playing_blocks_bars_fade_in_as_the_mouse_comes_and_out_as_it_goes(cx: &mut TestAppContext) {
    let (_, mut cx) = playing(cx);
    let middle = point(WINDOW_SIZE.width / 2., WINDOW_SIZE.height / 2.);
    move_to(&mut cx, middle);
    mouse_out(&mut cx);
    assert_eq!(drawn(&mut cx), NONE, "the mouse gone");

    fade_over(&mut cx, SLOWLY);
    move_to(&mut cx, middle);
    cx.executor().advance_clock(A_MOMENT * 2);
    let coming = controls_in(&mut cx);
    assert!(partway(coming), "{coming}: on their way in");
    assert_eq!(drawn(&mut cx), BARS, "both");
    mouse_out(&mut cx);
    cx.executor().advance_clock(A_MOMENT);
    let going = controls_in(&mut cx);
    assert!(
        partway(going) && going <= coming + 0.01,
        "{going}: on their way out from about where they got, {coming}"
    );

    fade_over(&mut cx, QUICKLY);
    move_to(&mut cx, middle);
    finish_quick_fades(&mut cx);
    assert_eq!(controls_in(&mut cx), 1., "all the way in");
    mouse_out(&mut cx);
    finish_quick_fades(&mut cx);
    assert_eq!(drawn(&mut cx), NONE, "gone once out");

    move_to(&mut cx, middle);
    finish_quick_fades(&mut cx);
    fade_over(&mut cx, SLOWLY);
    rest(&mut cx);
    cx.executor().advance_clock(A_MOMENT);
    let resting = controls_in(&mut cx);
    assert!(
        partway(1. - resting),
        "{resting}: on their way out as it rests"
    );
}

#[gpui::test]
fn showing_video_only_fades_all_over_the_video_out_and_back(cx: &mut TestAppContext) {
    let (window, mut cx) = playing(cx);
    let video_only = |on, cx: &mut VisualTestContext| {
        window
            .update(cx, |player_window, window, cx| {
                player_window.set_video_only(on, window, cx)
            })
            .unwrap();
        cx.run_until_parked();
    };
    // Shown always, the bars show wherever the mouse is.
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.controls = ControlsVisibility::Always)
    });
    cx.run_until_parked();
    assert_eq!(controls_in(&mut cx), 1.);

    fade_over(&mut cx, SLOWLY);
    video_only(true, &mut cx);
    assert_eq!(drawn(&mut cx), BARS, "still drawn");
    cx.executor().advance_clock(A_MOMENT);
    let going = controls_in(&mut cx);
    assert!(partway(1. - going), "{going}: on their way out");
    // A note shown meanwhile fades with them.
    let name = block.read_with(&cx, |block, _| block.id().to_string());
    TestAppContext::update(&cx, |cx| {
        api::run(Invocation::new("block.audio.volume_up").on_block(name), cx)
    })
    .unwrap();
    cx.run_until_parked();
    let noted = block
        .read_with(&cx, |block, _| block.noted())
        .expect("noted");
    let note = (testing::painted(&mut cx).into_iter())
        .find(|(text, _)| text.as_ref() == noted)
        .map(|(_, at)| at.center())
        .expect("the note drawn");
    let note_in = opacity_at(&mut cx, note);
    assert!(partway(1. - note_in), "{note_in}: the note too");

    fade_over(&mut cx, QUICKLY);
    video_only(false, &mut cx);
    finish_quick_fades(&mut cx);
    assert_eq!(controls_in(&mut cx), 1., "back from where they got");
    video_only(true, &mut cx);
    finish_quick_fades(&mut cx);
    assert_eq!(drawn(&mut cx), NONE, "gone once out");

    fade_over(&mut cx, SLOWLY);
    video_only(false, &mut cx);
    cx.executor().advance_clock(A_MOMENT);
    let coming = controls_in(&mut cx);
    assert!(partway(coming), "{coming}: on their way back");

    // With no time to take, at once.
    fade_over(&mut cx, Duration::ZERO);
    video_only(true, &mut cx);
    assert_eq!(drawn(&mut cx), NONE);
}

#[gpui::test]
fn only_the_block_the_mouse_is_over_shows_its_bars(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4"), fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 2, cx));
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.panels = PanelLook::Glass));
    let views = (window.view())
        .read_with(&cx, |view, _| view.views())
        .unwrap();
    let hovered = |cx: &VisualTestContext| {
        views
            .iter()
            .map(|view| view.read_with(cx, |view, _| view.hovered))
            .collect::<Vec<_>>()
    };
    let blocks = [find(&mut cx, "block-0"), find(&mut cx, "block-1")];
    let seek = find(&mut cx, "seek");
    for (at, block) in blocks.iter().enumerate() {
        move_to(&mut cx, block.center());
        let over = (0..2).map(|i| i == at).collect::<Vec<_>>();
        assert_eq!(hovered(&cx), over, "as the mouse moves, drawn again or not");
        // The controls' panel, low in each block where the seek bar is.
        let shown = blocks
            .iter()
            .map(|block| opacity_at(&mut cx, point(block.center().x, seek.center().y)))
            .collect::<Vec<_>>();
        let only = (0..2)
            .map(|i| if i == at { 1. } else { 0. })
            .collect::<Vec<_>>();
        assert_eq!(shown, only, "block {at}'s alone");
    }
    // Between them, the mouse in the window, they're drawn, unseen.
    move_to(
        &mut cx,
        point(
            (blocks[0].right() + blocks[1].left()) / 2.,
            blocks[0].center().y,
        ),
    );
    assert_eq!(hovered(&cx), [false, false]);
    assert_eq!(drawn(&mut cx), BARS, "drawn");
    let seek = find(&mut cx, "seek").center();
    assert_eq!(opacity_at(&mut cx, seek), 0., "unseen");
    // Onto a block, off its buttons: it's hovered before it's drawn again,
    // as one casting isn't for frames.
    move_to(
        &mut cx,
        point(blocks[1].left() + px(8.), blocks[1].center().y),
    );
    assert_eq!(hovered(&cx), [false, true], "as the mouse comes");
}

#[gpui::test]
fn a_new_file_takes_the_tracks_menu_away_at_once(cx: &mut TestAppContext) {
    let (window, mut cx) = playing(cx);
    move_to(
        &mut cx,
        point(WINDOW_SIZE.width / 2., WINDOW_SIZE.height / 2.),
    );
    fade_over(&mut cx, QUICKLY);
    testing::click(&mut cx, "tracks");
    finish_quick_fades(&mut cx);
    assert!(shows(&mut cx, "track-0"), "open");

    fade_over(&mut cx, SLOWLY);
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    block.update(&mut cx, |block, cx| {
        block.play_instead(fixture("clip.mp4"), cx)
    });
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    assert!(shows(&mut cx, "tracks"), "its controls");
    assert!(!shows(&mut cx, "track-0"), "the old file's tracks gone");
}

#[gpui::test]
fn a_playing_blocks_bars_stay_as_a_menu_over_it_closes(cx: &mut TestAppContext) {
    let (_, mut cx) = playing(cx);
    move_to(
        &mut cx,
        point(WINDOW_SIZE.width / 2., WINDOW_SIZE.height / 2.),
    );
    testing::click(&mut cx, "tracks");
    fade_over(&mut cx, SLOWLY);
    // The mouse on the menu, which has the block, under it, unhovered.
    testing::click(&mut cx, "track-0");
    assert_eq!(controls_in(&mut cx), 1., "pinned while it fades out");

    fade_over(&mut cx, Duration::ZERO);
    testing::click(&mut cx, "tracks");
    testing::click(&mut cx, "track-0");
    assert!(!shows(&mut cx, "track-0"), "closed");
    assert_eq!(
        controls_in(&mut cx),
        1.,
        "the mouse over the block once the menu's gone, unmoved"
    );
}

/// Whether `view` is drawn again for each of the next three frames its
/// window asks for.
fn drawn_for_frames(view: &Entity<BlockView>, cx: &mut VisualTestContext) -> bool {
    (0..3).all(|_| {
        let before = view.read_with(cx, |view, _| view.hooks.renders);
        cx.update(|window, cx| window.run_next_frame(cx));
        cx.run_until_parked();
        view.read_with(cx, |view, _| view.hooks.renders) > before
    })
}

/// Draw the frames its window asks for till `view` isn't drawn for three
/// running: whether it comes to rest in 500. Each is drawn once its
/// player has the frame due, however long its decoder takes.
fn rests(view: &Entity<BlockView>, cx: &mut VisualTestContext) -> bool {
    let block = view.read_with(cx, |view, _| view.block.clone());
    let mut still = 0;
    for _ in 0..500 {
        testing::until(|| {
            block.read_with(cx, |block, _| {
                block.player().has_what_is_due(Duration::ZERO)
            })
        });
        let before = view.read_with(cx, |view, _| view.hooks.renders);
        cx.update(|window, cx| window.run_next_frame(cx));
        cx.run_until_parked();
        still = if view.read_with(cx, |view, _| view.hooks.renders) == before {
            still + 1
        } else {
            0
        };
        if still == 3 {
            return true;
        }
    }
    false
}

#[gpui::test]
fn a_resting_block_is_drawn_for_each_frame_as_all_over_its_video_fades(cx: &mut TestAppContext) {
    let (window, mut cx) = playing(cx);
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    let name = block.read_with(&cx, |block, _| block.id().to_string());
    TestAppContext::update(&cx, |cx| {
        api::run(Invocation::new("block.playback.pause").on_block(name), cx)
    })
    .unwrap();
    let view = testing::view_of(window, &block, &cx);
    assert!(rests(&view, &mut cx), "paused");
    let video_only = |on, cx: &mut VisualTestContext| {
        window
            .update(cx, |player_window, window, cx| {
                player_window.set_video_only(on, window, cx)
            })
            .unwrap();
        cx.run_until_parked();
    };

    fade_over(&mut cx, SLOWLY);
    video_only(true, &mut cx);
    assert!(drawn_for_frames(&view, &mut cx), "fading out");
    fade_over(&mut cx, QUICKLY);
    video_only(false, &mut cx);
    assert!(rests(&view, &mut cx), "once back");
}

/// Step its window as the display refreshes, the clock moving a frame
/// each time, till a step leaves it idle: whether one does.
fn stands_still(cx: &mut VisualTestContext) -> bool {
    (0..500).any(|_| {
        cx.executor().advance_clock(Duration::from_millis(8));
        cx.simulate_step()
    })
}

#[gpui::test]
fn a_paused_blocks_window_stands_still_till_something_changes(cx: &mut TestAppContext) {
    let (window, mut cx) = playing(cx);
    for _ in 0..10 {
        cx.executor().advance_clock(Duration::from_millis(8));
        assert!(!cx.simulate_step(), "stood still playing");
    }
    pause(window, &mut cx);
    assert!(stands_still(&mut cx), "never stood still paused");
    let (_, woken) = cx.idling();
    // Time passing changes nothing.
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert_eq!(cx.idling(), (true, woken), "woken paused");

    // Woken by what changes it, then still again.
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    let run = |command: &str, cx: &mut VisualTestContext| {
        let name = block.read_with(cx, |block, _| block.id().to_string());
        TestAppContext::update(cx, |cx| {
            api::run(Invocation::new(command).on_block(name), cx)
        })
        .unwrap();
        cx.run_until_parked();
    };
    run("block.audio.volume_down", &mut cx);
    assert_eq!(cx.idling(), (false, woken + 1), "not woken by a change");
    assert!(stands_still(&mut cx), "never stood still again");

    // Played, it steps on.
    run("block.playback.play", &mut cx);
    assert!(!cx.idling().0, "not woken by play");
    for _ in 0..10 {
        cx.executor().advance_clock(Duration::from_millis(8));
        assert!(!cx.simulate_step(), "stood still playing again");
    }
}

#[gpui::test]
fn a_seek_wakes_a_paused_blocks_window_standing_still_till_its_frame_shows(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = playing(cx);
    pause(window, &mut cx);
    assert!(stands_still(&mut cx), "never stood still paused");
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    let name = block.read_with(&cx, |block, _| block.id().to_string());
    TestAppContext::update(&cx, |cx| {
        let seek =
            Invocation::new("block.playback.seek").with_args(serde_json::json!({"time": 1.2}));
        api::run(seek.on_block(name), cx)
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!cx.idling().0, "not woken by a seek");

    // It steps on, the decoder taking what time it takes, till the frame
    // there is drawn; then stands still.
    loop {
        let seen = testing::changes();
        cx.executor().advance_clock(Duration::from_millis(8));
        let idle = cx.simulate_step();
        let shown = block.read_with(&cx, |block, _| block.player().frame_pts());
        let landed = shown.is_some_and(|pts| (pts - 1.2).abs() < 0.02);
        if idle {
            assert!(landed, "stood still at {shown:?}, not 1.2");
            break;
        }
        // The next step once the decoder has the frame.
        let decoded = block.read_with(&cx, |block, _| {
            block.player().has_what_is_due(Duration::ZERO)
        });
        if !decoded {
            testing::wait_for_change(seen);
        }
    }
}

#[gpui::test]
fn the_pointer_reaching_a_paused_blocks_controls_wakes_its_decoder_resting(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = playing(cx);
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    let rest = Duration::from_millis(200);
    block.read_with(&cx, |block, _| {
        (block.player()).rest_after(rest, Duration::from_secs(60))
    });
    pause(window, &mut cx);
    let resting = |cx: &mut TestAppContext| {
        testing::tick(window, cx);
        block.read_with(cx, |block, _| block.player().is_resting())
    };
    // Its decoder looking at the time each step.
    let rested = (0..5).any(|_| {
        testing::step_clock(&mut cx, rest);
        block.read_with(&cx, |block, _| block.player().decoder_looked_again());
        resting(&mut cx)
    });
    assert!(rested, "never rested");
    let shown = block.read_with(&cx, |block, _| block.player().frame_pts());

    // Over the picture, its bars come in: it rests still.
    testing::hover(&mut cx, "block-0");
    assert!(shows(&mut cx, "seek"));
    assert!(resting(&mut cx), "woken off the controls");
    // Onto the seek bar, it wakes, the same frame shown.
    testing::hover(&mut cx, "seek");
    testing::wait_until(&mut cx, |cx| !resting(cx));
    let now = block.read_with(&cx, |block, _| block.player().frame_pts());
    assert_eq!(now, shown);
}

#[gpui::test]
fn a_blocks_bars_are_drawn_only_while_they_can_show_playing_or_paused(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let middle = point(WINDOW_SIZE.width / 2., WINDOW_SIZE.height / 2.);

    move_to(&mut cx, middle);
    assert_eq!(drawn(&mut cx), BARS, "the mouse over it");
    rest(&mut cx);
    assert_eq!(drawn(&mut cx), NONE, "the mouse resting");
    move_to(&mut cx, middle + point(px(5.), px(5.)));
    assert_eq!(drawn(&mut cx), BARS, "moved");

    hover(&mut cx, "seek");
    rest(&mut cx);
    assert_eq!(drawn(&mut cx), BARS, "resting on them");
    mouse_out(&mut cx);
    assert_eq!(drawn(&mut cx), NONE, "the mouse gone");
    // Back, it's off them, as they go once it rests.
    move_to(&mut cx, middle);
    assert_eq!(drawn(&mut cx), BARS);
    rest(&mut cx);
    assert_eq!(drawn(&mut cx), NONE, "resting off them");

    // Paused from the keys, they follow the mouse as they do playing: not
    // drawn till it moves.
    pause(window, &mut cx);
    assert_eq!(drawn(&mut cx), NONE, "paused, the mouse resting");
    move_to(&mut cx, middle);
    assert_eq!(drawn(&mut cx), BARS, "paused, the mouse over it");
    rest(&mut cx);
    assert_eq!(drawn(&mut cx), NONE, "paused, the mouse resting again");
    move_to(&mut cx, middle + point(px(5.), px(5.)));
    mouse_out(&mut cx);
    assert_eq!(drawn(&mut cx), NONE, "paused, the mouse gone");

    // Shown always, they're drawn wherever the mouse is.
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.controls = ControlsVisibility::Always)
    });
    assert_eq!(drawn(&mut cx), BARS, "shown always");
}

#[gpui::test]
fn a_click_on_the_picture_hides_the_bars_and_the_pointer_till_the_mouse_moves(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = playing(cx);
    let view = (window.view())
        .read_with(&cx, |view, _| view.views()[0].clone())
        .unwrap();
    let pointer_hidden =
        |cx: &mut VisualTestContext| view.read_with(cx, |view, cx| view.pointer_hidden(cx));
    let middle = point(WINDOW_SIZE.width / 2., WINDOW_SIZE.height / 2.);
    let click = |cx: &mut VisualTestContext| {
        cx.simulate_click(middle, Modifiers::none());
        cx.executor().advance_clock(double_click::interval());
        cx.run_until_parked();
    };
    for state in ["playing", "paused"] {
        move_to(&mut cx, middle);
        assert_eq!(drawn(&mut cx), BARS, "{state}");
        assert!(!pointer_hidden(&mut cx), "{state}: the pointer shows");
        click(&mut cx);
        assert_eq!(drawn(&mut cx), NONE, "{state}, clicked");
        assert!(
            pointer_hidden(&mut cx),
            "{state}, clicked: the pointer hides"
        );
        move_to(&mut cx, middle + point(px(5.), px(5.)));
        assert_eq!(drawn(&mut cx), BARS, "{state}, moved");
        assert!(!pointer_hidden(&mut cx), "{state}, moved: the pointer back");
        pause(window, &mut cx);
    }

    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.controls = ControlsVisibility::Always)
    });
    click(&mut cx);
    assert_eq!(drawn(&mut cx), BARS, "shown always, they stay");
    assert!(!pointer_hidden(&mut cx), "and so does the pointer");
}

/// A click at `at`, the one that activates the window where `first` is
/// (as macOS says of it), and the double-click time passing with no
/// second one.
fn click(cx: &mut VisualTestContext, at: Point<Pixels>, first: bool) {
    cx.simulate_event(MouseDownEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 1,
        first_mouse: first,
    });
    cx.simulate_event(MouseUpEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 1,
    });
    cx.executor().advance_clock(double_click::interval());
    cx.run_until_parked();
}

#[gpui::test]
fn a_click_into_a_window_not_active_leaves_the_bars_till_the_mouse_rests_or_clicks_again(
    cx: &mut TestAppContext,
) {
    let (_, mut cx) = playing(cx);
    let active = |cx: &mut VisualTestContext, active: bool| {
        if active {
            cx.update(|window, _| window.activate_window());
            cx.run_until_parked();
        } else {
            cx.deactivate_window();
        }
    };
    active(&mut cx, true);
    let middle = find(&mut cx, "block-0").center();
    move_to(&mut cx, middle);
    // Which of the bars fit changes with the test window's size; that
    // they show is what's asked, not which.
    let shown = |cx: &mut VisualTestContext| drawn(cx).contains(&"seek");
    assert!(shown(&mut cx), "the mouse over it");
    rest(&mut cx);
    assert_eq!(drawn(&mut cx), NONE, "resting");

    // The click that activates the window, as macOS has it: once it's
    // active, the press saying it was the first.
    click(&mut cx, middle, true);
    assert!(shown(&mut cx), "the first click shows them");
    rest(&mut cx);
    assert_eq!(drawn(&mut cx), NONE, "till the mouse rests");
    click(&mut cx, middle, true);
    click(&mut cx, middle, false);
    assert_eq!(drawn(&mut cx), NONE, "clicked again, they go");

    // Pressed while the window isn't active yet, as elsewhere.
    // The test window may take another size as it's let go of: the bars
    // show as for a resize till the mouse rests.
    active(&mut cx, false);
    rest(&mut cx);
    assert_eq!(drawn(&mut cx), NONE, "resting, the window not active");
    let middle = find(&mut cx, "block-0").center();
    click(&mut cx, middle, false);
    assert!(shown(&mut cx), "clicked into the window not active");
    rest(&mut cx);
    assert_eq!(drawn(&mut cx), NONE, "till the mouse rests");
    click(&mut cx, middle, false);
    active(&mut cx, true);
    click(&mut cx, middle, false);
    assert_eq!(drawn(&mut cx), NONE, "clicked again once it is");
}

#[gpui::test]
fn a_click_bringing_a_block_in_front_leaves_its_bars_till_the_mouse_rests_or_clicks_again(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4"), fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 2, cx));
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.panels = PanelLook::Glass));
    let in_front = |cx: &VisualTestContext| {
        window
            .read_with(cx, |player_window, _| {
                let front = (player_window.active_player()).map(|block| block.entity_id());
                (player_window.all_blocks().iter())
                    .position(|block| Some(block.entity_id()) == front)
            })
            .unwrap()
    };
    let blocks = [find(&mut cx, "block-0"), find(&mut cx, "block-1")];

    // Brought in front by the mouse coming over it, a click on it hides
    // them, as on the one there was.
    move_to(&mut cx, blocks[1].center());
    assert_eq!(in_front(&cx), Some(1));
    click(&mut cx, blocks[1].center(), false);
    assert_eq!(drawn(&mut cx), NONE, "clicked where it was in front");

    // Brought in front by the click alone, it shows them.
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.block_focus = BlockFocus::Clicked);
    });
    move_to(&mut cx, blocks[0].center());
    assert_eq!(in_front(&cx), Some(1), "passed over");
    rest(&mut cx);
    click(&mut cx, blocks[0].center(), false);
    assert_eq!(in_front(&cx), Some(0), "clicked");
    assert_eq!(drawn(&mut cx), BARS, "they show as it comes in front");
    rest(&mut cx);
    assert_eq!(drawn(&mut cx), NONE, "till the mouse rests");
    move_to(&mut cx, blocks[1].center());
    click(&mut cx, blocks[1].center(), false);
    assert_eq!(in_front(&cx), Some(1));
    assert_eq!(drawn(&mut cx), BARS);
    click(&mut cx, blocks[1].center(), false);
    assert_eq!(drawn(&mut cx), NONE, "clicked again, they go");
}

#[gpui::test]
fn a_block_draws_its_picture_whole_or_filling_it(cx: &mut TestAppContext) {
    let (window, mut cx) = playing(cx);
    let block = window
        .read_with(&cx, |player_window, _| player_window.all_blocks().remove(0))
        .unwrap();
    let view = testing::view_of(window, &block, &cx);
    let drawn = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        view.read_with(cx, |view, _| view.picture_bounds.get())
            .expect("drawn")
    };
    let bounds = find(&mut cx, "block-0");
    let close = |a: Pixels, b: Pixels| (f32::from(a) - f32::from(b)).abs() < 1.;

    // clip.mp4 is 4:3, in a block of another shape.
    let whole = drawn(&mut cx);
    let shape = f32::from(whole.size.width) / f32::from(whole.size.height);
    assert!((shape - 4. / 3.).abs() < 0.02, "{whole:?}");
    assert!(
        whole.size.width < bounds.size.width - px(2.)
            || whole.size.height < bounds.size.height - px(2.),
        "letterboxed in {bounds:?}: {whole:?}"
    );
    assert!(
        close(whole.center().x, bounds.center().x) && close(whole.center().y, bounds.center().y)
    );

    block.update(&mut cx, |view, cx| view.set_fit(VideoFit::Fill, cx));
    let filled = drawn(&mut cx);
    assert!(
        close(filled.size.width, bounds.size.width)
            && close(filled.size.height, bounds.size.height)
            && close(filled.origin.x, bounds.origin.x)
            && close(filled.origin.y, bounds.origin.y),
        "all of {bounds:?}: {filled:?}"
    );
}

#[gpui::test]
fn a_file_read_too_slowly_says_it_waits_where_it_is_till_it_plays_on(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.autoplay = false));
    let block = open_in(window, "clip.mp4", &mut cx);
    let says = |cx: &mut VisualTestContext| {
        testing::tick(window, cx);
        shows(cx, "buffering")
    };
    // A read of its first second is held, as a slow disk holds it.
    let read = Arc::new(media::testing::Gate::default());
    block.update(&mut cx, |block, _| {
        block.player().hold_reading(40, read.clone());
        block.seek(Seconds(0.));
        block.play();
    });
    assert!(!says(&mut cx), "sought, it plays at once");
    read.wait_reached(1);
    // All that was read is decoded before each step.
    let ran_dry = |cx: &mut VisualTestContext| {
        block.read_with(cx, |block, _| block.player().decoder_looked_again());
        says(cx)
    };
    while !ran_dry(&mut cx) {
        cx.executor().advance_clock(testing::STEP);
        cx.update(|_, cx| crate::audio::AudioEngine::mix_for(testing::STEP, cx));
    }
    let at = block.read_with(&cx, |block, _| block.bar_position());
    assert!(at < 1.5, "it waits at {at}");
    cx.executor().advance_clock(Duration::from_secs(5));
    assert!(says(&mut cx));
    let still = block.read_with(&cx, |block, _| (block.bar_position(), block.is_playing()));
    assert_eq!(still, (at, true), "it stays there");
    read.open();
    let on = testing::play_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| block.bar_position() > at + 0.2)
    });
    assert!(on && !says(&mut cx), "it plays on");
}

#[gpui::test]
fn a_stream_says_it_waits_only_while_it_plays(cx: &mut TestAppContext) {
    // Its server stops halfway through for longer than the test.
    let addr = http::serve(stream_media(), Some(Duration::from_secs(60)));
    let source = Source::parse_url(&format!("http://{addr}/stream.ts")).unwrap();
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_sources(vec![source], cx)
        })
        .unwrap();
    let says = |cx: &mut VisualTestContext| {
        testing::tick(window, cx);
        shows(cx, "buffering")
    };
    // Past a second: it can wait at its start too, its first picture up,
    // the stream's first half on its way.
    let played = |cx: &VisualTestContext| {
        window
            .read_with(cx, |player_window, cx| {
                (player_window.all_blocks().first())
                    .is_some_and(|block| block.read(cx).bar_position() > 1.0)
            })
            .unwrap()
    };
    // It plays till the server stops, then says so, the app's clock moving
    // on once it has what's due, as long as that takes.
    while !(says(&mut cx) && played(&cx)) {
        testing::step_clock(&mut cx, testing::STEP);
    }

    pause(window, &mut cx);
    assert!(!says(&mut cx), "paused, it waits for nothing");
    let run = |cx: &mut VisualTestContext, command| {
        TestAppContext::update(cx, |cx| api::run(Invocation::new(command), cx)).unwrap();
        cx.run_until_parked();
    };
    run(&mut cx, "block.playback.next_frame");
    assert!(!says(&mut cx), "nor stepping a frame on");
    run(&mut cx, "block.playback.previous_frame");
    assert!(!says(&mut cx), "or back");
    // Playing, it waits again, once it has played what came.
    run(&mut cx, "block.playback.play");
    while !says(&mut cx) {
        testing::step_clock(&mut cx, testing::STEP);
    }
}

/// Two copies of tone.m4a in a folder of their own, a picture beside them
/// as their cover.
fn sounds_sharing_a_cover() -> Vec<PathBuf> {
    let folder = crate::files::test_folder("sounds-sharing-a-cover");
    std::fs::create_dir_all(&folder).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let picture = root.join("resources/macos/dmg-background.tiff");
    std::fs::copy(picture, folder.join("cover.tiff")).unwrap();
    ["1.m4a", "2.m4a"]
        .map(|name| {
            let path = folder.join(name);
            std::fs::copy(fixture("tone.m4a"), &path).unwrap();
            path
        })
        .to_vec()
}

#[gpui::test]
fn sound_files_sharing_a_cover_go_from_one_to_the_next_with_nothing_between(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.several_files = SeveralFiles::Playlist
        })
    });
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(sounds_sharing_a_cover(), cx)
        })
        .unwrap();
    // No circle for none shows while its cover is looked for.
    let first = |cx: &VisualTestContext| {
        window
            .read_with(cx, |player_window, _| {
                player_window.all_blocks().first().cloned()
            })
            .unwrap()
    };
    testing::wait_in_window(&mut cx, |cx| {
        assert!(!shows(cx, "sound-no-cover"), "no circle for none");
        first(cx).is_some_and(|block| {
            block.read_with(cx, |block, _| {
                block.player().is_playing() && block.player().cover().is_some()
            })
        })
    });
    let block = first(&cx).unwrap();
    assert!(shows(&mut cx, "sound-cover-art"), "its cover");
    mouse_out(&mut cx);
    fade_over(&mut cx, SLOWLY);
    assert_eq!(drawn(&mut cx), NONE);

    // Played to its end, the next one plays: its cover and its tags show
    // all along, in each frame, and nothing more.
    block.update(&mut cx, |block, cx| {
        let duration = block.duration().expect("its length");
        block.seek_to(Seconds(duration - 0.2), cx);
    });
    let mut next_plays = false;
    for _ in 0..625 {
        testing::step_clock(&mut cx, Duration::from_millis(16));
        let (next, known) = block.read_with(&cx, |block, _| {
            let player = block.player();
            let next = block.file().is_some_and(|file| file.ends_with("2.m4a"));
            (next, player.is_known() && player.cover_known())
        });
        assert!(shows(&mut cx, "sound-cover-art"), "the cover");
        assert!(!shows(&mut cx, "sound-no-cover"), "no circle for none");
        assert!(shows(&mut cx, "sound-title"), "its tags, not Opening…");
        assert_eq!(drawn(&mut cx), NONE, "the bars");
        if next && known {
            next_plays = true;
            break;
        }
    }
    assert!(next_plays, "the next plays, within 10 s of the app's clock");
    shows(&mut cx, "sound-cover-art");
    assert!(
        block.read_with(&cx, |block, _| block.held_cover().is_none()),
        "what showed of the first let go"
    );
}

#[gpui::test]
fn the_mouse_brings_a_block_in_front_or_only_a_click_as_settings_say(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4"), fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 2, cx));
    let in_front = |cx: &VisualTestContext| {
        window
            .read_with(cx, |player_window, _| {
                let front = (player_window.active_player()).map(|block| block.entity_id());
                (player_window.all_blocks().iter())
                    .position(|block| Some(block.entity_id()) == front)
            })
            .unwrap()
    };
    let blocks = [find(&mut cx, "block-0"), find(&mut cx, "block-1")];
    move_to(&mut cx, blocks[1].center());
    assert_eq!(in_front(&cx), Some(1), "the one the mouse is over");
    move_to(&mut cx, blocks[0].center());
    assert_eq!(in_front(&cx), Some(0));

    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.block_focus = BlockFocus::Clicked);
    });
    move_to(&mut cx, blocks[1].center());
    assert_eq!(
        in_front(&cx),
        Some(0),
        "passed over, as on the way to the menu bar"
    );
    cx.simulate_click(blocks[1].center(), Modifiers::none());
    assert_eq!(in_front(&cx), Some(1), "clicked");
    move_to(&mut cx, blocks[0].center());
    assert_eq!(in_front(&cx), Some(1));
}

/// A block moved to another window lets go of what it drew in this one:
/// the cover it held from the sound file before, as its frame; holding
/// it, it doesn't.
#[gpui::test]
fn a_block_moved_away_lets_go_of_the_cover_it_held_here(cx: &mut TestAppContext) {
    let (window, mut cx) = playing(cx);
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    let view = (window.view())
        .read_with(&cx, |view, _| view.view_of(&block))
        .unwrap()
        .expect("drawn");
    let held = Arc::new(RenderImage::new(vec![image::Frame::new(
        image::RgbaImage::new(1, 1),
    )]));
    let buried = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.graveyard.buried());

    block.update(&mut cx, |block, _| block.hold_cover(held.clone()));
    assert!(!buried(&mut cx).contains(&held.id), "held, it's kept");
    view.update(&mut cx, |view, cx| view.moved_away(cx));
    assert!(buried(&mut cx).contains(&held.id), "moved, it's let go of");
}

/// The view drawing the window's only block.
fn view_of_block(window: PlayerWindowHandle, cx: &VisualTestContext) -> Entity<BlockView> {
    let block = window
        .read_with(cx, |player_window, _| player_window.all_blocks()[0].clone())
        .unwrap();
    (window.view())
        .read_with(cx, |view, _| view.view_of(&block))
        .unwrap()
        .expect("drawn")
}

/// The blur of the cover `view` shows, as the window draws it now.
fn cover_blur(view: &Entity<BlockView>, cx: &mut VisualTestContext) -> Option<ImageId> {
    find(cx, "block-0");
    cx.update(|_, cx| {
        let shown = view.read(cx).cover_background.shown(ui::now(cx));
        shown.last().map(|(image, _)| image.id)
    })
}

/// Whether `view` let go of `image`: buried, or dropped from the atlas
/// already.
fn let_go_of(view: &Entity<BlockView>, image: ImageId, cx: &VisualTestContext) -> bool {
    view.read_with(cx, |view, _| {
        view.graveyard.buried().contains(&image) || view.graveyard.dropped().contains(&image)
    })
}

/// A sound file's cover is blurred once, while Music Mode says to fill its
/// block with the blur; turned off, it lets go of it, and turned on, it
/// blurs it again.
#[gpui::test]
fn a_sounds_block_blurs_its_cover_while_settings_say(cx: &mut TestAppContext) {
    let (window, mut cx, block) = testing::playing_with_a_cover(cx, "cover-blur-settings");
    let view = view_of_block(window, &cx);
    let cover = block.read_with(&cx, |block, _| block.cover().unwrap().id);
    let blurred = cover_blur(&view, &mut cx).expect("blurred");
    assert_ne!(blurred, cover, "a picture of its own");
    assert_eq!(cover_blur(&view, &mut cx), Some(blurred), "made once");

    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.music_mode.cover_background = false);
    });
    assert_eq!(cover_blur(&view, &mut cx), None);
    assert!(let_go_of(&view, blurred, &cx));
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.music_mode.cover_background = true);
    });
    let again = cover_blur(&view, &mut cx).expect("blurred again");
    assert_ne!(again, blurred);
    assert!(!let_go_of(&view, again, &cx), "kept while it shows");
}

/// A block moved to another window, or closed, lets go of the blur of its
/// cover with what else it drew.
#[gpui::test]
fn a_block_moved_away_or_closed_lets_go_of_its_cover_blur(cx: &mut TestAppContext) {
    let (window, mut cx, _) = testing::playing_with_a_cover(cx, "cover-blur-gone");
    let view = view_of_block(window, &cx);
    let blurred = cover_blur(&view, &mut cx).expect("blurred");
    view.update(&mut cx, |view, cx| view.moved_away(cx));
    assert!(let_go_of(&view, blurred, &cx), "moved");
    let shown = cx.update(|_, cx| view.read(cx).cover_background.shown(ui::now(cx)));
    assert!(shown.is_empty());

    // Drawn here again, it's blurred again.
    let blurred = cover_blur(&view, &mut cx).expect("blurred");
    view.update(&mut cx, |view, cx| view.release_pictures(cx));
    assert!(let_go_of(&view, blurred, &cx), "closed");
}

#[gpui::test]
fn a_video_has_no_cover_blur(cx: &mut TestAppContext) {
    let (window, mut cx) = playing(cx);
    let view = view_of_block(window, &cx);
    assert_eq!(cover_blur(&view, &mut cx), None);
}

/// The window's block goes on to `path`, and once it's known whether that
/// has a cover, it's drawn: its cover, if any.
fn go_on_to(
    block: &Entity<Block>,
    path: PathBuf,
    cx: &mut VisualTestContext,
) -> Option<Arc<RenderImage>> {
    block.update(cx, |block, cx| block.play_instead(path.clone(), cx));
    testing::wait_until(cx, |cx| {
        block.read_with(cx, |block, _| {
            let player = block.player();
            player.is_known() && player.cover_known()
        })
    });
    find(cx, "block-0");
    block.read_with(cx, |block, _| block.player().cover())
}

/// What a sound's block draws in one frame.
#[derive(Debug, PartialEq)]
struct CoverFrame {
    /// The cover that faces; none for the circle that stands in for one.
    faces: Option<ImageId>,
    /// How far it's turned, and whether it's drawn in perspective.
    turned: f32,
    projected: bool,
    /// How many blurs of covers fill it.
    blurs: usize,
}

/// The frame drawn now.
fn cover_frame(view: &Entity<BlockView>, cx: &mut VisualTestContext) -> CoverFrame {
    find(cx, "block-0");
    cx.update(|window, cx| {
        let (view, now) = (view.read(cx), ui::now(cx));
        let (faces, turned) = view.cover_turn.at(now).expect("a sound's");
        CoverFrame {
            faces: faces.as_ref().map(|cover| cover.id),
            turned,
            projected: !window.painted_projections().is_empty(),
            blurs: view.cover_background.shown(now).len(),
        }
    })
}

/// Each frame from now till nothing of the cover moves, the last the one at
/// rest.
fn frames_till_at_rest(view: &Entity<BlockView>, cx: &mut VisualTestContext) -> Vec<CoverFrame> {
    let mut frames = vec![cover_frame(view, cx)];
    let moves = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| view.read(cx).cover_turn.turning(ui::now(cx)))
    };
    while moves(cx) {
        assert!(frames.len() < 100, "it never ends: {:?}", frames.last());
        testing::step_clock(cx, Duration::from_millis(16));
        frames.push(cover_frame(view, cx));
    }
    frames
}

/// Two sound files' covers in green and yellow, as no other here has.
const GREENS: [[u8; 3]; 2] = [[30, 200, 40], [200, 200, 30]];

/// Going on to a file with another cover turns the one before over into it,
/// in perspective, a little more each frame, while its blur fades in over
/// the one before's; then the first cover and its blur are let go of, not
/// sooner, and the next's stay.
#[gpui::test]
fn a_sounds_cover_turns_over_into_the_next_files(cx: &mut TestAppContext) {
    let (window, mut cx, block) = testing::playing_with_a_cover(cx, "cover-turn-1");
    let view = view_of_block(window, &cx);
    let first = block.read_with(&cx, |block, _| block.cover().unwrap().id);
    let first_blur = cover_blur(&view, &mut cx).expect("blurred");
    let at_rest = |cover| CoverFrame {
        faces: Some(cover),
        turned: 0.,
        projected: false,
        blurs: 1,
    };
    assert_eq!(cover_frame(&view, &mut cx), at_rest(first), "at once");

    let next = testing::sound_with_a_cover_of("cover-turn-2", GREENS);
    let next = go_on_to(&block, next, &mut cx).expect("its cover").id;
    let next_blur = cover_blur(&view, &mut cx).expect("blurred");
    for drawn in [first, first_blur, next, next_blur] {
        assert!(!let_go_of(&view, drawn, &cx), "still drawn");
    }
    let frames = frames_till_at_rest(&view, &mut cx);
    let (last, moving) = frames.split_last().unwrap();
    assert_eq!(last, &at_rest(next));
    assert!(moving.len() > 20, "{}", moving.len());
    // From facing, over edge on, to facing again: as one turn of π.
    let mut before = -1.;
    for frame in moving {
        let over = match frame.faces {
            Some(faces) if faces == first => frame.turned,
            faces => {
                assert_eq!(faces, Some(next));
                frame.turned + PI
            }
        };
        assert!(over > before, "{before} {frame:?}");
        assert_eq!(frame.projected, frame.turned != 0., "{frame:?}");
        assert_eq!(frame.blurs, 2, "{frame:?}");
        before = over;
    }
    for (image, gone) in [
        (first, true),
        (first_blur, true),
        (next, false),
        (next_blur, false),
    ] {
        assert_eq!(let_go_of(&view, image, &cx), gone);
    }
}

/// Paused, its window draws each frame of the turn, and stands still once
/// the next cover faces.
#[gpui::test]
fn a_paused_sounds_cover_turns_all_the_way_with_nothing_else_moving(cx: &mut TestAppContext) {
    let (window, mut cx, block) = testing::playing_with_a_cover(cx, "cover-paused-1");
    let view = view_of_block(window, &cx);
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.autoplay = false));
    pause(window, &mut cx);
    let first = cover_frame(&view, &mut cx).faces.unwrap();
    assert!(stands_still(&mut cx), "never stood still paused");
    let next = testing::sound_with_a_cover_of("cover-paused-2", GREENS);
    go_on_to(&block, next, &mut cx);
    assert!(!block.read_with(&cx, |block, _| block.is_playing()));
    let frame = Duration::from_millis(8);
    for at in 1..COVER_TURN.as_millis() / frame.as_millis() {
        cx.executor().advance_clock(frame);
        assert!(!cx.simulate_step(), "stood still at frame {at}");
    }
    assert!(!let_go_of(&view, first, &cx), "drawn till the end");
    assert!(stands_still(&mut cx), "never stood still again");
    assert!(let_go_of(&view, first, &cx));
}

/// A file with the same picture, as those of an album in folders of their
/// own have, takes its place with no turn.
#[gpui::test]
fn a_sounds_cover_does_not_turn_into_the_same_picture(cx: &mut TestAppContext) {
    let (window, mut cx, block) = testing::playing_with_a_cover(cx, "same-cover-1");
    let view = view_of_block(window, &cx);
    let first = cover_frame(&view, &mut cx).faces;
    let next = testing::sound_with_a_cover("same-cover-2");
    let next = go_on_to(&block, next, &mut cx).map(|cover| cover.id);
    assert_ne!(next, first, "read anew");
    let frame = cover_frame(&view, &mut cx);
    assert_eq!((frame.faces, frame.projected), (next, false));
    assert!(let_go_of(&view, first.unwrap(), &cx));
}

/// The circle that stands in for a cover is drawn as see-through as
/// `opacity` says.
fn assert_circle_shows(cx: &mut VisualTestContext, opacity: f32) {
    let circle = find(cx, "sound-no-cover");
    let (quads, color) =
        cx.update(|window, cx| (window.painted_quads(), Theme::get(window, cx).surface_hover));
    let drawn: Vec<_> = (quads.into_iter())
        .filter(|(bounds, _)| *bounds == circle)
        .map(|(_, background)| background)
        .collect();
    assert_eq!(drawn, [Background::from(color).opacity(opacity)]);
}

/// Before a file with no cover it turns over into the circle that stands in
/// for one, its blur fading out; from the circle, into the next cover.
#[gpui::test]
fn a_sounds_cover_turns_over_into_none_and_back(cx: &mut TestAppContext) {
    let (window, mut cx, block) = testing::playing_with_a_cover(cx, "cover-to-none");
    let view = view_of_block(window, &cx);
    let first = cover_frame(&view, &mut cx).faces;
    let faces = |frames: &[CoverFrame]| {
        let mut faces: Vec<_> = frames.iter().map(|frame| frame.faces).collect();
        faces.dedup();
        faces
    };

    assert!(go_on_to(&block, fixture("tone.m4a"), &mut cx).is_none());
    assert!(shows(&mut cx, "sound-cover-art"), "the first's, turning");
    assert!(!shows(&mut cx, "sound-no-cover"), "not yet");
    let frames = frames_till_at_rest(&view, &mut cx);
    assert_eq!(faces(&frames), [first, None]);
    assert_eq!(frames.last().unwrap().blurs, 0);
    assert!(shows(&mut cx, "sound-no-cover") && !shows(&mut cx, "sound-cover-art"));
    assert_circle_shows(&mut cx, 1.);

    let next = testing::sound_with_a_cover_of("cover-from-none", GREENS);
    let next = go_on_to(&block, next, &mut cx).map(|cover| cover.id);
    testing::step_clock(&mut cx, COVER_TURN * 3 / 8);
    let frame = cover_frame(&view, &mut cx);
    assert_eq!(frame.faces, None, "till it's edge on");
    assert!(frame.turned > 0.1 && !frame.projected, "{frame:?}");
    assert_circle_shows(&mut cx, frame.turned.cos());
    assert_eq!(faces(&frames_till_at_rest(&view, &mut cx)), [None, next]);
    assert!(shows(&mut cx, "sound-cover-art") && !shows(&mut cx, "sound-no-cover"));
}

/// Where motion is reduced, the next cover and its blur show at once, and
/// those before are let go of.
#[gpui::test]
fn with_motion_reduced_a_sounds_cover_changes_at_once(cx: &mut TestAppContext) {
    let (window, mut cx, block) = testing::playing_with_a_cover(cx, "cover-reduced-1");
    let view = view_of_block(window, &cx);
    cx.update(|_, cx| ui::motion::set_reduced(true, cx));
    let first = cover_frame(&view, &mut cx).faces.unwrap();
    let first_blur = cover_blur(&view, &mut cx).unwrap();
    let next = testing::sound_with_a_cover_of("cover-reduced-2", GREENS);
    let next = go_on_to(&block, next, &mut cx).map(|cover| cover.id);
    let at_rest = CoverFrame {
        faces: next,
        turned: 0.,
        projected: false,
        blurs: 1,
    };
    assert_eq!(cover_frame(&view, &mut cx), at_rest);
    assert!(let_go_of(&view, first, &cx) && let_go_of(&view, first_blur, &cx));
}

/// A block moved to another window, or closed, as its cover turns lets go
/// of both covers and both blurs.
#[gpui::test]
fn a_block_gone_as_its_cover_turns_lets_go_of_both(cx: &mut TestAppContext) {
    let (window, mut cx, block) = testing::playing_with_a_cover(cx, "cover-turn-gone-1");
    let view = view_of_block(window, &cx);
    for way in ["moved", "closed"] {
        assert_eq!(cover_frame(&view, &mut cx).blurs, 1, "the one before");
        let colors = if way == "moved" {
            GREENS
        } else {
            [[9; 3], [250; 3]]
        };
        let next = testing::sound_with_a_cover_of(&format!("cover-turn-{way}"), colors);
        go_on_to(&block, next, &mut cx);
        testing::step_clock(&mut cx, COVER_TURN / 4);
        let frame = cover_frame(&view, &mut cx);
        assert!(frame.projected && frame.blurs == 2, "{way}: {frame:?}");
        let drawn: Vec<ImageId> = view.read_with(&cx, |view, cx| {
            let blurs = view.cover_background.shown(ui::now(cx)).into_iter();
            let covers = view.cover_turn.pictures().into_iter();
            covers
                .chain(blurs.map(|(blur, _)| blur))
                .map(|image| image.id)
                .collect()
        });
        assert_eq!(drawn.len(), 4, "{way}");
        view.update(&mut cx, |view, cx| {
            match way {
                "moved" => view.moved_away(cx),
                _ => view.release_pictures(cx),
            }
            assert!(view.cover_turn.pictures().is_empty(), "{way}");
            assert!(view.cover_background.shown(ui::now(cx)).is_empty(), "{way}");
        });
        for image in drawn {
            assert!(let_go_of(&view, image, &cx), "{way}: {image:?}");
        }
    }
}
