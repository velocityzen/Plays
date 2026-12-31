use gpui::{Bounds, Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::*;
use crate::api::{self, Error, Invocation};
use crate::testing::{self, fixture, press};
use media::Source;
use media::zoom::MAX_ZOOM;

/// A window that plays `file`, paused, and its block.
fn open(file: &str, cx: &mut TestAppContext) -> (VisualTestContext, Entity<Block>) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture(file)], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let blocks = window.read_with(&cx, |player_window, _| player_window.all_blocks());
    let block = blocks.unwrap().remove(0);
    block.update(&mut cx, |block, _| block.pause());
    cx.run_until_parked();
    (cx, block)
}

fn run(cx: &mut VisualTestContext, command: &str, args: Value) -> Result<Value, Error> {
    let invocation = Invocation {
        args,
        ..Invocation::new(command)
    };
    let done = TestAppContext::update(cx, |cx| api::run(invocation, cx));
    cx.run_until_parked();
    done
}

/// Where the picture of `block` is, whole, and its block.
fn picture(block: &Entity<Block>, cx: &VisualTestContext) -> (Bounds<Pixels>, Bounds<Pixels>) {
    block.read_with(cx, |block, _| {
        let room = block.room().expect("a video");
        (block.zoom.picture(&room), room.bounds)
    })
}

fn zoomed(block: &Entity<Block>, cx: &VisualTestContext) -> (f32, Option<String>) {
    block.read_with(cx, |block, _| (block.zoom_percent(), block.noted()))
}

fn at(percent: f32) -> (f32, Option<String>) {
    (percent, Some(format!("Zoom {percent}%")))
}

#[gpui::test]
fn its_keys_zoom_from_stop_to_stop_and_no_further(cx: &mut TestAppContext) {
    let (mut cx, block) = open("clip.mp4", cx);
    press(&mut cx, "secondary-=");
    assert_eq!(zoomed(&block, &cx), at(125.));
    press(&mut cx, "secondary-+");
    assert_eq!(zoomed(&block, &cx), at(150.));
    press(&mut cx, "secondary--");
    assert_eq!(zoomed(&block, &cx), at(125.));
    // From between two stops, to the next one either way.
    run(&mut cx, "block.video.set_zoom", json!({"zoom": 250})).unwrap();
    assert_eq!(zoomed(&block, &cx), at(250.));
    press(&mut cx, "secondary--");
    assert_eq!(zoomed(&block, &cx), at(200.));

    for _ in 0..STOPS.len() {
        press(&mut cx, "secondary-=");
    }
    assert_eq!(zoomed(&block, &cx), at(MAX_ZOOM * 100.));
    for _ in 0..STOPS.len() {
        press(&mut cx, "secondary--");
    }
    assert_eq!(zoomed(&block, &cx), at(100.));
    assert!(!block.read_with(&cx, |block, _| block.zoom().is_zoomed()));
}

#[gpui::test]
fn a_zoom_it_cannot_have_is_refused(cx: &mut TestAppContext) {
    let (mut cx, block) = open("clip.mp4", cx);
    for zoom in [json!(99), json!(1601), json!("large"), Value::Null] {
        let args = json!({"zoom": zoom});
        assert!(
            run(&mut cx, "block.video.set_zoom", args).is_err(),
            "{zoom}"
        );
    }
    assert_eq!(zoomed(&block, &cx).0, 100.);
}

#[gpui::test]
fn looking_to_a_side_shows_more_of_it_up_to_the_edge(cx: &mut TestAppContext) {
    let (mut cx, block) = open("clip.mp4", cx);
    press(&mut cx, "secondary-shift-left");
    let note = Some("Zoom in first".to_string());
    assert_eq!(zoomed(&block, &cx), (100., note));

    run(&mut cx, "block.video.set_zoom", json!({"zoom": 400})).unwrap();
    let (middle, room) = picture(&block, &cx);
    let step = room.size.map(|length| length * LOOK_STEP);
    press(&mut cx, "secondary-shift-right");
    press(&mut cx, "secondary-shift-down");
    let (picture_now, _) = picture(&block, &cx);
    let went = middle.origin - picture_now.origin;
    assert!((went.x - step.width).abs() < px(0.1), "{went:?} {step:?}");
    assert!((went.y - step.height).abs() < px(0.1), "{went:?} {step:?}");

    for _ in 0..20 {
        press(&mut cx, "secondary-shift-left");
        press(&mut cx, "secondary-shift-up");
    }
    let (corner, _) = picture(&block, &cx);
    assert!(
        (corner.origin - room.origin).magnitude() < 0.1,
        "{corner:?}"
    );
    // It goes back from the edge at once.
    press(&mut cx, "secondary-shift-right");
    let (back, _) = picture(&block, &cx);
    assert!((corner.origin.x - back.origin.x - step.width).abs() < px(0.1));
}

/// A command reaches a block in a window that no screen shows, too.
#[gpui::test]
fn a_block_that_was_not_drawn_yet_looks_to_a_side(cx: &mut TestAppContext) {
    let (mut cx, block) = open("clip.mp4", cx);
    let center = block.update(&mut cx, |block, cx| {
        block.drawn_in.set(Bounds::default());
        block.set_zoom(400., cx);
        block.look_towards(Towards::Right, cx);
        block.look_towards(Towards::Up, cx);
        block.zoom.center()
    });
    // A quarter of a block that shows a quarter of the picture.
    assert_eq!(center, (0.5625, 0.4375));
}

#[gpui::test]
fn it_ends_with_a_reset_or_another_file(cx: &mut TestAppContext) {
    let (mut cx, block) = open("clip.mp4", cx);
    let zoom = json!({"zoom": 300});
    run(&mut cx, "block.video.set_zoom", zoom.clone()).unwrap();
    run(&mut cx, "block.video.reset_zoom", Value::Null).unwrap();
    assert_eq!(zoomed(&block, &cx), at(100.));

    run(&mut cx, "block.video.set_zoom", zoom.clone()).unwrap();
    run(&mut cx, "block.video.reset_picture", Value::Null).unwrap();
    assert_eq!(zoomed(&block, &cx).0, 100.);

    run(&mut cx, "block.video.set_zoom", zoom).unwrap();
    let next = Source::File(fixture("clip-one-key.mp4"));
    block.update(&mut cx, |block, cx| {
        block.open_in_place(next, Default::default(), cx)
    });
    cx.run_until_parked();
    assert_eq!(zoomed(&block, &cx).0, 100.);
}

#[gpui::test]
fn a_file_with_no_video_has_no_zoom(cx: &mut TestAppContext) {
    let (mut cx, block) = open("tone.m4a", cx);
    for keys in ["secondary-=", "secondary--", "secondary-shift-up"] {
        press(&mut cx, keys);
        let note = Some("No video".to_string());
        assert_eq!(zoomed(&block, &cx), (100., note), "{keys}");
    }
}

#[gpui::test]
fn a_picture_that_plays_on_a_device_has_no_zoom_here(cx: &mut TestAppContext) {
    let (_, mut cx, block, ..) = testing::casting_a_clip(cx);
    run(&mut cx, "block.video.zoom_in", Value::Null).unwrap();
    let note = Some("The picture plays on the device it casts to".to_string());
    assert_eq!(zoomed(&block, &cx), (100., note));
}

/// The part that shows is the same in a window of another size.
#[gpui::test]
fn the_middle_stays_in_the_middle_as_the_window_grows(cx: &mut TestAppContext) {
    let (mut cx, block) = open("clip.mp4", cx);
    run(&mut cx, "block.video.set_zoom", json!({"zoom": 800})).unwrap();
    press(&mut cx, "secondary-shift-right");
    let middle = |cx: &VisualTestContext| {
        let (picture, room) = picture(&block, cx);
        let from = room.center() - picture.origin;
        (from.x / picture.size.width, from.y / picture.size.height)
    };
    let (before, small) = (middle(&cx), picture(&block, &cx).1);
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let (after, large) = (middle(&cx), picture(&block, &cx).1);
    assert_ne!(small.size, large.size);
    assert!((before.0 - after.0).abs() < 0.001, "{before:?} {after:?}");
    assert!((before.1 - after.1).abs() < 0.001, "{before:?} {after:?}");
}
