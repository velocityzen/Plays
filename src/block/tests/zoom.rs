use gpui::{Bounds, Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::*;
use crate::api::{self, Error, Invocation};
use crate::testing::{self, fixture, press};
use media::Source;
use media::hdr::ColorFormat;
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

/// Where `block` looks, in whole degrees, and whether it shows a view into a
/// sphere.
fn looking(block: &Entity<Block>, cx: &VisualTestContext) -> (f32, f32, bool) {
    block.read_with(cx, |block, _| {
        let Facing { yaw, pitch } = block.facing();
        (yaw.round(), pitch.round(), block.is_sphere())
    })
}

fn project(cx: &mut VisualTestContext, projection: Value) -> Result<Value, Error> {
    let args = json!({"projection": projection});
    run(cx, "block.video.set_projection", args)
}

#[gpui::test]
fn its_keys_turn_the_view_of_a_sphere_and_a_command_looks_to_the_front(cx: &mut TestAppContext) {
    let (mut cx, block) = open("clip.mp4", cx);
    assert_eq!(looking(&block, &cx), (0., 0., false));
    project(&mut cx, json!("360")).unwrap();
    assert_eq!(looking(&block, &cx), (0., 0., true));
    // With no zoom, unlike a flat picture.
    press(&mut cx, "secondary-shift-right");
    press(&mut cx, "secondary-shift-up");
    let (yaw, pitch, _) = looking(&block, &cx);
    assert!(yaw > 5. && pitch > 5., "{yaw} {pitch}");
    press(&mut cx, "secondary-shift-down");
    press(&mut cx, "secondary-shift-left");
    let (yaw, pitch, _) = looking(&block, &cx);
    assert!(yaw.abs() <= 3. && pitch.abs() <= 1., "{yaw} {pitch}");

    // Zoomed in, a step is smaller, and the front is as near as before.
    for _ in 0..4 {
        press(&mut cx, "secondary-=");
    }
    let near = zoomed(&block, &cx).0;
    assert!(near > 100.);
    for _ in 0..3 {
        press(&mut cx, "secondary-shift-left");
    }
    assert!(looking(&block, &cx).0 < -5.);
    let told = run(&mut cx, "block.inspect", Value::Null).unwrap();
    let told = &told["picture"];
    assert_eq!(told["projection"], "360");
    assert_eq!(told["facing"]["yaw"], json!(looking(&block, &cx).0));
    assert_eq!(told["zoom"], json!(near));
    run(&mut cx, "block.video.look_to_front", Value::Null).unwrap();
    assert_eq!(looking(&block, &cx), (0., 0., true));
    assert_eq!(zoomed(&block, &cx), (near, Some("Front".into())));

    // Flat again, it's whole.
    press(&mut cx, "secondary-shift-left");
    project(&mut cx, json!("off")).unwrap();
    assert_eq!(looking(&block, &cx), (0., 0., false));
    assert_eq!(zoomed(&block, &cx).0, 100.);
    press(&mut cx, "secondary-shift-left");
    let first = Some("Zoom in first".to_owned());
    assert_eq!(zoomed(&block, &cx), (100., first.clone()));
    run(&mut cx, "block.video.look_to_front", Value::Null).unwrap();
    assert_eq!(zoomed(&block, &cx), (100., first));
}

#[gpui::test]
fn the_middle_of_a_flat_picture_is_its_front(cx: &mut TestAppContext) {
    let (mut cx, block) = open("clip.mp4", cx);
    run(&mut cx, "block.video.set_zoom", json!({"zoom": 400})).unwrap();
    let middle = picture(&block, &cx).0;
    press(&mut cx, "secondary-shift-left");
    assert_ne!(picture(&block, &cx).0, middle);
    run(&mut cx, "block.video.look_to_front", Value::Null).unwrap();
    assert_eq!(picture(&block, &cx).0, middle);
    assert_eq!(zoomed(&block, &cx), (400., Some("Middle".into())));
}

#[gpui::test]
fn half_a_sphere_turns_to_its_edge_and_back_as_the_zoom_ends(cx: &mut TestAppContext) {
    let (mut cx, block) = open("clip.mp4", cx);
    project(&mut cx, json!("180")).unwrap();
    let to_the_right = |cx: &mut VisualTestContext| {
        for _ in 0..40 {
            press(cx, "secondary-shift-right");
        }
        looking(&block, cx).0
    };
    // 100 degrees of its 180 show, along the longer side.
    assert_eq!(to_the_right(&mut cx), 40.);
    run(&mut cx, "block.video.set_zoom", json!({"zoom": 400})).unwrap();
    assert!(to_the_right(&mut cx) > 65.);
    run(&mut cx, "block.video.reset_zoom", Value::Null).unwrap();
    assert_eq!(looking(&block, &cx).0, 40.);
}

#[gpui::test]
fn a_projection_goes_with_a_reset_or_another_file(cx: &mut TestAppContext) {
    let (mut cx, block) = open("clip.mp4", cx);
    let look_aside = |cx: &mut VisualTestContext| {
        project(cx, json!("360")).unwrap();
        press(cx, "secondary-shift-left");
        let (yaw, _, sphere) = looking(&block, cx);
        assert!(yaw < 0. && sphere);
    };
    look_aside(&mut cx);
    run(&mut cx, "block.video.reset_picture", Value::Null).unwrap();
    assert_eq!(looking(&block, &cx), (0., 0., false));

    look_aside(&mut cx);
    block.update(&mut cx, |block, cx| {
        let next = Source::File(fixture("clip-one-key.mp4"));
        block.open_in_place(next, Default::default(), cx)
    });
    testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| block.framing().is_some())
    });
    assert_eq!(looking(&block, &cx), (0., 0., false));
}

#[gpui::test]
fn what_is_no_projection_or_has_no_picture_is_refused(cx: &mut TestAppContext) {
    let (mut cx, block) = open("clip.mp4", cx);
    assert!(project(&mut cx, json!("dome")).is_err());
    assert!(project(&mut cx, json!(360)).is_err());
    assert_eq!(looking(&block, &cx), (0., 0., false));

    let (mut cx, sound) = open("tone.m4a", &mut cx);
    project(&mut cx, json!("360")).unwrap();
    assert_eq!(looking(&sound, &cx), (0., 0., false));
    let none = Some("No video".to_owned());
    assert_eq!(zoomed(&sound, &cx), (100., none.clone()));
    run(&mut cx, "block.video.look_to_front", Value::Null).unwrap();
    assert_eq!(zoomed(&sound, &cx), (100., none));
}

#[gpui::test]
fn a_color_format_is_set_by_name_and_told(cx: &mut TestAppContext) {
    let (mut cx, block) = open("clip.mp4", cx);
    let set = |cx: &mut VisualTestContext, format: Value| {
        run(
            cx,
            "block.video.set_color_format",
            json!({"color_format": format}),
        )
    };
    let told = |cx: &mut VisualTestContext| {
        let told = run(cx, "block.inspect", Value::Null).unwrap();
        told["picture"]["color_format"].clone()
    };
    assert_eq!(told(&mut cx), Value::Null);
    for format in ["sdr", "hdr10", "hdr-p3", "hlg"] {
        set(&mut cx, json!(format)).unwrap();
        assert_eq!(told(&mut cx), json!(format));
        let read_as = block.read_with(&cx, |block, _| block.adjustments().colors);
        assert_eq!(read_as.map(ColorFormat::key), Some(format));
    }
    // What is none of them is refused, and nothing changes.
    for wrong in [json!("p3"), json!("HLG"), json!(""), json!(10)] {
        assert!(set(&mut cx, wrong).is_err());
        assert_eq!(told(&mut cx), json!("hlg"));
    }
    set(&mut cx, Value::Null).unwrap();
    assert_eq!(told(&mut cx), Value::Null);
}
