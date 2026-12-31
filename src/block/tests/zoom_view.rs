//! A pinch, a wheel or two fingers with ⌘, and the mouse on a zoomed picture.

use gpui::{
    Bounds, Entity, Modifiers, MouseButton, PinchEvent, Pixels, Point, ScrollDelta,
    ScrollWheelEvent, TestAppContext, TouchPhase, VisualTestContext, point, px,
};
use media::zoom::Room;
use serde_json::{Value, json};

use crate::api;
use crate::block::Block;
use crate::player_window::PlayerWindowHandle;
use crate::testing::{self, double_click, drag_from, find, fixture, hold_from};

/// A window with a paused video in each block, one for each of `files`.
fn open(
    files: &[&str],
    cx: &mut TestAppContext,
) -> (PlayerWindowHandle, VisualTestContext, Vec<Entity<Block>>) {
    let (window, mut cx) = testing::start(cx);
    let paths = files.iter().map(|file| fixture(file)).collect();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        testing::tick_and_check_started(window, files.len(), cx)
    });
    let blocks = window
        .read_with(&cx, |player_window, _| player_window.all_blocks())
        .unwrap();
    for block in &blocks {
        block.update(&mut cx, |block, _| block.pause());
    }
    cx.run_until_parked();
    (window, cx, blocks)
}

/// Fingers at `at` in `phase` of a pinch, `delta` further apart.
fn pinch(cx: &mut VisualTestContext, at: Point<Pixels>, phase: TouchPhase, delta: f32) {
    cx.simulate_event(PinchEvent {
        position: at,
        delta,
        phase,
        ..PinchEvent::default()
    });
    cx.run_until_parked();
}

/// A scroll at `at` by `delta`, with `modifiers` held.
fn scroll(
    cx: &mut VisualTestContext,
    at: Point<Pixels>,
    delta: ScrollDelta,
    touch_phase: TouchPhase,
    modifiers: Modifiers,
) {
    cx.simulate_event(ScrollWheelEvent {
        position: at,
        delta,
        touch_phase,
        modifiers,
        ..ScrollWheelEvent::default()
    });
    cx.run_until_parked();
}

fn percent(block: &Entity<Block>, cx: &VisualTestContext) -> f32 {
    block.read_with(cx, |block, _| block.zoom_percent())
}

fn set_zoom(block: &Entity<Block>, percent: f32, cx: &mut VisualTestContext) {
    block.update(cx, |block, cx| block.set_zoom(percent, cx));
    cx.run_until_parked();
}

/// Where the picture of `block` is, whole.
fn picture(block: &Entity<Block>, cx: &VisualTestContext) -> Bounds<Pixels> {
    block.read_with(cx, |block, _| {
        let bounds = block.drawn_in().get();
        let fitted = block.framing().unwrap().fit(bounds, block.fills());
        block.zoom().picture(&Room { bounds, fitted })
    })
}

/// The point of the picture at `at`, in fractions of the picture.
fn under(at: Point<Pixels>, block: &Entity<Block>, cx: &VisualTestContext) -> (f32, f32) {
    let picture = picture(block, cx);
    let from = at - picture.origin;
    (from.x / picture.size.width, from.y / picture.size.height)
}

fn assert_close(one: (f32, f32), other: (f32, f32)) {
    let off = (one.0 - other.0).abs().max((one.1 - other.1).abs());
    assert!(off < 0.001, "{one:?} is not {other:?}");
}

/// The commands that ran since the last look.
fn ran(cx: &mut VisualTestContext) -> Vec<(String, Value)> {
    let ran = cx.update(|_, cx| api::hooks::recorded(cx));
    ran.into_iter().map(|run| (run.command, run.args)).collect()
}

#[gpui::test]
fn a_pinch_zooms_at_the_pointer_and_is_run_as_one_command(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = open(&["clip.mp4"], cx);
    let block = &blocks[0];
    cx.update(|_, cx| api::hooks::intercept(cx));
    let at = find(&mut cx, "block-0").center() + point(px(60.), px(20.));
    let before = under(at, block, &cx);
    pinch(&mut cx, at, TouchPhase::Started, 0.);
    pinch(&mut cx, at, TouchPhase::Moved, 1.);
    pinch(&mut cx, at, TouchPhase::Moved, 1.);
    assert_eq!(percent(block, &cx), 400.);
    assert_close(under(at, block, &cx), before);
    assert_eq!(ran(&mut cx), [], "not yet");
    pinch(&mut cx, at, TouchPhase::Ended, 0.);
    let zoom = ("block.video.set_zoom".to_string(), json!({"zoom": 400.}));
    assert_eq!(ran(&mut cx), [zoom]);

    pinch(&mut cx, at, TouchPhase::Started, 0.);
    pinch(&mut cx, at, TouchPhase::Moved, -0.9);
    pinch(&mut cx, at, TouchPhase::Ended, 0.);
    assert_eq!(percent(block, &cx), 100.);
}

/// What the picture is painted at is where the zoom has it.
#[cfg(target_os = "macos")]
#[gpui::test]
fn the_picture_is_painted_zoomed(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = open(&["clip.mp4"], cx);
    let block = &blocks[0];
    let painted = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.update(|window, _| window.painted_videos()).remove(0).0
    };
    let fitted = painted(&mut cx);
    set_zoom(block, 300., &mut cx);
    let zoomed = painted(&mut cx);
    assert!((zoomed.size.width - fitted.size.width * 3.).abs() < px(0.1));
    assert!((zoomed.origin - picture(block, &cx).origin).magnitude() < 0.1);
    set_zoom(block, 100., &mut cx);
    assert_eq!(painted(&mut cx), fitted);
}

#[gpui::test]
fn a_pinch_is_of_the_block_it_starts_over(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = open(&["clip.mp4", "clip-ip.mkv"], cx);
    let [first, second] = [0, 1].map(|at| find(&mut cx, ["block-0", "block-1"][at]).center());
    pinch(&mut cx, first, TouchPhase::Started, 0.);
    pinch(&mut cx, second, TouchPhase::Moved, 1.);
    pinch(&mut cx, second, TouchPhase::Ended, 0.);
    assert_eq!(percent(&blocks[0], &cx), 200.);
    assert_eq!(percent(&blocks[1], &cx), 100.);
}

#[gpui::test]
fn a_pinch_over_what_has_no_picture_here_does_nothing(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = open(&["tone.m4a"], cx);
    let at = find(&mut cx, "block-0").center();
    cx.update(|_, cx| api::hooks::intercept(cx));
    for (phase, delta) in [
        (TouchPhase::Started, 0.),
        (TouchPhase::Moved, 1.),
        (TouchPhase::Ended, 0.),
    ] {
        pinch(&mut cx, at, phase, delta);
    }
    assert_eq!(percent(&blocks[0], &cx), 100.);
    assert_eq!(ran(&mut cx), []);
    assert_eq!(blocks[0].read_with(&cx, |block, _| block.noted()), None);
}

/// The end of a pinch can get lost, as when the system takes the fingers.
#[gpui::test]
fn a_wheel_after_a_pinch_that_never_ended_changes_the_volume(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = open(&["clip.mp4"], cx);
    let block = &blocks[0];
    block.update(&mut cx, |block, cx| block.set_volume_to(0.5, cx));
    let at = find(&mut cx, "block-0").center();
    pinch(&mut cx, at, TouchPhase::Started, 0.);
    pinch(&mut cx, at, TouchPhase::Moved, 1.);
    let up = ScrollDelta::Lines(point(0., 3.));
    scroll(&mut cx, at, up, TouchPhase::Moved, Modifiers::none());
    assert_eq!(percent(block, &cx), 200.);
    let volume = block.read_with(&cx, |block, _| block.player().volume());
    assert!(volume > 0.5, "{volume}");
}

#[gpui::test]
fn a_wheel_with_the_command_key_zooms_and_not_the_volume(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = open(&["clip.mp4"], cx);
    let block = &blocks[0];
    // Larger than its block both ways, so that it has no gaps to keep even.
    set_zoom(block, 200., &mut cx);
    let at = find(&mut cx, "block-0").center() - point(px(50.), px(30.));
    let (before, volume) = (
        under(at, block, &cx),
        block.read_with(&cx, |block, _| block.player().volume()),
    );
    let held = Modifiers::secondary_key();
    for _ in 0..12 {
        let up = ScrollDelta::Lines(point(0., 3.));
        scroll(&mut cx, at, up, TouchPhase::Moved, held);
    }
    // Twice as large after six notches, and again after six more.
    assert_eq!(percent(block, &cx), 800.);
    assert_close(under(at, block, &cx), before);
    for _ in 0..20 {
        let down = ScrollDelta::Lines(point(0., -3.));
        scroll(&mut cx, at, down, TouchPhase::Moved, held);
    }
    assert_eq!(percent(block, &cx), 100.);
    let now = block.read_with(&cx, |block, _| block.player().volume());
    assert_eq!(now, volume);
}

#[gpui::test]
fn two_fingers_move_a_zoomed_picture_and_a_wheel_the_volume(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = open(&["clip.mp4"], cx);
    let block = &blocks[0];
    block.update(&mut cx, |block, cx| block.set_volume_to(0.5, cx));
    set_zoom(block, 400., &mut cx);
    let at = find(&mut cx, "block-0").center();
    let before = picture(block, &cx).origin;
    let none = Modifiers::none();
    let by = |x: f32, y: f32| ScrollDelta::Pixels(point(px(x), px(y)));
    scroll(&mut cx, at, by(0., 0.), TouchPhase::Started, none);
    scroll(&mut cx, at, by(30., -20.), TouchPhase::Moved, none);
    scroll(&mut cx, at, by(0., 0.), TouchPhase::Ended, none);
    let went = picture(block, &cx).origin - before;
    assert!((went - point(px(30.), px(-20.))).magnitude() < 0.1);
    let (volume, position) =
        block.read_with(&cx, |block, _| (block.player().volume(), block.position()));
    assert_eq!(volume, 0.5);

    let up = ScrollDelta::Lines(point(0., 3.));
    scroll(&mut cx, at, up, TouchPhase::Moved, none);
    assert!(block.read_with(&cx, |block, _| block.player().volume()) > 0.5);
    assert_eq!(block.read_with(&cx, |block, _| block.position()), position);
}

/// How many times the first block moved the window.
fn window_moves(
    window: PlayerWindowHandle,
    block: &Entity<Block>,
    cx: &VisualTestContext,
) -> usize {
    testing::view_of(window, block, cx).read_with(cx, |view, _| view.hooks.window_moves)
}

#[gpui::test]
fn a_drag_moves_a_zoomed_picture_and_the_window_without_a_zoom(cx: &mut TestAppContext) {
    let (window, mut cx, blocks) = open(&["clip.mp4"], cx);
    let block = &blocks[0];
    let at = find(&mut cx, "block-0").center();
    let by = point(px(40.), px(24.));
    drag_from(&mut cx, at, by);
    assert_eq!(window_moves(window, block, &cx), 1);

    set_zoom(block, 400., &mut cx);
    let before = picture(block, &cx).origin;
    drag_from(&mut cx, at, by);
    let went = picture(block, &cx).origin - before;
    assert!((went - by).magnitude() < 0.1, "{went:?}");
    assert_eq!(window_moves(window, block, &cx), 1, "not the window");

    // Let go, it stays there.
    cx.simulate_mouse_move(at + by + by, None, Modifiers::none());
    assert_eq!(picture(block, &cx).origin, before + went);
}

#[gpui::test]
fn with_the_option_key_a_drag_does_what_it_does_without_a_zoom(cx: &mut TestAppContext) {
    let (window, mut cx, blocks) = open(&["clip.mp4"], cx);
    let block = &blocks[0];
    set_zoom(block, 400., &mut cx);
    let (at, before) = (find(&mut cx, "block-0").center(), picture(block, &cx));
    let alt = Modifiers::alt();
    cx.simulate_mouse_move(at, None, alt);
    cx.simulate_mouse_down(at, MouseButton::Left, alt);
    let to = at + point(px(40.), px(0.));
    cx.simulate_mouse_move(to, MouseButton::Left, alt);
    cx.simulate_mouse_up(to, MouseButton::Left, alt);
    assert_eq!(window_moves(window, block, &cx), 1);
    assert_eq!(picture(block, &cx), before);
}

#[gpui::test]
fn a_double_click_on_a_zoomed_picture_still_maximizes_the_block(cx: &mut TestAppContext) {
    let (window, mut cx, blocks) = open(&["clip.mp4", "clip-ip.mkv"], cx);
    set_zoom(&blocks[0], 400., &mut cx);
    let before = picture(&blocks[0], &cx);
    let small = find(&mut cx, "block-0").size;
    double_click(&mut cx, "block-0");
    cx.run_until_parked();
    assert_ne!(find(&mut cx, "block-0").size, small);
    assert_ne!(picture(&blocks[0], &cx), before, "as large as its block");
    assert_eq!(percent(&blocks[0], &cx), 400.);
    assert_eq!(window_moves(window, &blocks[0], &cx), 0);
}

#[gpui::test]
fn the_picture_is_let_go_of_as_another_file_opens(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = open(&["clip-one-key.mp4"], cx);
    let block = &blocks[0];
    set_zoom(block, 400., &mut cx);
    let at = find(&mut cx, "block-0").center();
    let held = hold_from(&mut cx, at, point(px(30.), px(0.)));
    block.update(&mut cx, |block, cx| {
        let next = media::Source::File(fixture("clip.mp4"));
        block.open_in_place(next, Default::default(), cx)
    });
    testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| block.framing().is_some())
    });
    set_zoom(block, 200., &mut cx);
    let before = picture(block, &cx);
    cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
    assert_eq!(picture(block, &cx), before);
    cx.simulate_mouse_up(held, MouseButton::Left, Modifiers::none());
}

/// Shows `block` as 360° video.
fn surround(block: &Entity<Block>, cx: &mut VisualTestContext) {
    let whole = Some(media::sphere::Projection::Full);
    block.update(cx, |block, cx| block.set_projection(whole, cx));
    cx.run_until_parked();
}

/// Where `block` looks, in degrees to the right and up.
fn facing(block: &Entity<Block>, cx: &VisualTestContext) -> (f32, f32) {
    let facing = block.read_with(cx, |block, _| block.facing());
    (facing.yaw, facing.pitch)
}

/// What is in the middle goes along with the pointer, so a drag to the right
/// looks to the left.
#[gpui::test]
fn a_drag_turns_the_view_of_a_sphere_and_not_the_window(cx: &mut TestAppContext) {
    let (window, mut cx, blocks) = open(&["clip.mp4"], cx);
    let block = &blocks[0];
    surround(block, &mut cx);
    let at = find(&mut cx, "block-0").center();
    drag_from(&mut cx, at, point(px(40.), px(24.)));
    let (yaw, pitch) = facing(block, &cx);
    assert!(yaw < -1. && pitch > 1., "{yaw} {pitch}");
    assert_eq!(window_moves(window, block, &cx), 0);

    let alt = Modifiers::alt();
    cx.simulate_mouse_move(at, None, alt);
    cx.simulate_mouse_down(at, MouseButton::Left, alt);
    let to = at + point(px(40.), px(0.));
    cx.simulate_mouse_move(to, MouseButton::Left, alt);
    cx.simulate_mouse_up(to, MouseButton::Left, alt);
    assert_eq!(window_moves(window, block, &cx), 1);
    assert_eq!(facing(block, &cx), (yaw, pitch));
}

#[gpui::test]
fn two_fingers_turn_the_view_of_a_sphere_and_a_pinch_zooms_it(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = open(&["clip.mp4"], cx);
    let block = &blocks[0];
    surround(block, &mut cx);
    let at = find(&mut cx, "block-0").center() + point(px(60.), px(20.));
    let none = Modifiers::none();
    let by = |x: f32, y: f32| ScrollDelta::Pixels(point(px(x), px(y)));
    let position = block.read_with(&cx, |block, _| block.position());
    scroll(&mut cx, at, by(0., 0.), TouchPhase::Started, none);
    scroll(&mut cx, at, by(-30., 20.), TouchPhase::Moved, none);
    scroll(&mut cx, at, by(0., 0.), TouchPhase::Ended, none);
    let turned = facing(block, &cx);
    assert!(turned.0 > 1. && turned.1 > 1., "{turned:?}");
    assert_eq!(block.read_with(&cx, |block, _| block.position()), position);

    pinch(&mut cx, at, TouchPhase::Started, 0.);
    pinch(&mut cx, at, TouchPhase::Moved, 1.);
    pinch(&mut cx, at, TouchPhase::Ended, 0.);
    assert_eq!(percent(block, &cx), 200.);
    assert_eq!(facing(block, &cx), turned, "at its middle");
}

/// Its block has no bars, whatever its shape, zoomed or not.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_view_into_a_sphere_is_painted_over_all_of_its_block(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = open(&["clip.mp4"], cx);
    let block = &blocks[0];
    surround(block, &mut cx);
    for zoom in [100., 300.] {
        set_zoom(block, zoom, &mut cx);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let painted = cx.update(|window, _| window.painted_videos()).remove(0).0;
        let bounds = block.read_with(&cx, |block, _| block.drawn_in().get());
        let off = (painted.origin - bounds.origin).magnitude()
            + (painted.bottom_right() - bounds.bottom_right()).magnitude();
        assert!(off < 1., "{painted:?} in {bounds:?}");
    }
}
