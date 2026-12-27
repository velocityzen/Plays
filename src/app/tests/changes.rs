//! The menus and the events look again together as whatever changes
//! tells of it, and not while nothing changes.

use std::sync::Arc;
use std::time::Duration;

use futures::channel::mpsc::UnboundedReceiver;
use gpui::{TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use crate::api::events::{self, Event, Scope};
use crate::api::{self, Invocation};
use crate::app::menus::{self, MenuState};
use crate::audio::AudioEngine;
use crate::cast::fake::FakeTarget;
use crate::cast::{Casting, Shows};
use crate::player_window::{PlayerWindowHandle, all};
use crate::testing::{self, fixture};
use media::output::DeviceInfo;

/// A window with `file` open in it, known with the subtitle files beside
/// it, paused, and ticked since: all of it told.
fn opened(cx: &mut TestAppContext, file: &str) -> (PlayerWindowHandle, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture(file)], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        cx.read(|cx| {
            let blocks = all::blocks(cx);
            blocks.first().is_some_and(|block| {
                let player = block.read(cx).player();
                player.is_known() && player.subtitles_settled()
            })
        })
    });
    run(&mut cx, Invocation::new("block.playback.pause"));
    testing::wait_until_caught_up(&mut cx, testing::STEP);
    (window, cx)
}

/// Run `invocation`, and let what it set off settle.
fn run(cx: &mut VisualTestContext, invocation: Invocation) {
    TestAppContext::update(cx, |cx| api::run(invocation, cx)).unwrap();
    cx.run_until_parked();
}

/// How often the menus and the events have looked again.
fn looks(cx: &mut VisualTestContext) -> (usize, usize) {
    cx.run_until_parked();
    cx.update(|_, cx| {
        let menus = cx.default_global::<menus::Looked>().0;
        (menus, cx.default_global::<events::Looked>().0)
    })
}

/// How often each looked again from `before` till now.
fn looked_since(before: (usize, usize), cx: &mut VisualTestContext) -> (usize, usize) {
    let now = looks(cx);
    (now.0 - before.0, now.1 - before.1)
}

/// What `listener` was told since last asked, by type.
fn kinds(listener: &mut UnboundedReceiver<Event>) -> Vec<&'static str> {
    std::iter::from_fn(|| listener.try_recv().ok())
        .map(|event| event.kind)
        .collect()
}

/// What the menus show of `command`.
fn shown(cx: &mut VisualTestContext, command: &str) -> Value {
    cx.run_until_parked();
    cx.update(|_, cx| cx.global::<MenuState>().state(command).clone())
}

/// Each change the menus hear of reaches the events too, and the reverse:
/// a command done, a file reaching another chapter by itself as it plays,
/// and an output connecting. Each has both look again as often, and both
/// tell of it.
#[gpui::test]
fn the_menus_and_the_events_hear_of_each_change_together(cx: &mut TestAppContext) {
    let (_, mut cx) = opened(cx, "clip-chapters.mkv");
    let mut heard = TestAppContext::update(&cx, |cx| events::listen(Scope::All, false, cx));

    let before = looks(&mut cx);
    run(&mut cx, Invocation::new("block.playback.faster"));
    let (menus, events) = looked_since(before, &mut cx);
    assert_eq!(
        kinds(&mut heard),
        ["app.command_run", "block.playback.speed_changed"]
    );
    assert_eq!(shown(&mut cx, "block.playback.set_speed"), json!(1.25));
    assert!(menus > 0 && menus == events, "{menus} and {events}");

    // Played from before the second chapter into it, with no command.
    run(
        &mut cx,
        Invocation::new("block.playback.seek").with_args(json!({"time": 0.5})),
    );
    run(&mut cx, Invocation::new("block.playback.play_pause"));
    let before = looks(&mut cx);
    let mut told = kinds(&mut heard);
    let reached = testing::play_until(&mut cx, |_| {
        told.extend(kinds(&mut heard));
        told.contains(&"block.playback.chapter_changed")
    });
    assert!(reached, "{told:?}");
    assert_eq!(shown(&mut cx, "block.playback.go_to_chapter"), json!(2));
    let (menus, events) = looked_since(before, &mut cx);
    assert!(menus > 0 && menus == events, "{menus} and {events}");
    run(&mut cx, Invocation::new("block.playback.pause"));
    kinds(&mut heard);

    let usb = vec![DeviceInfo {
        id: "usb".into(),
        name: "USB DAC".into(),
        bluetooth: false,
        built_in_speakers: false,
    }];
    let before = looks(&mut cx);
    TestAppContext::update(&cx, |cx| AudioEngine::set_devices(usb.clone(), cx));
    let (menus, events) = looked_since(before, &mut cx);
    assert_eq!(kinds(&mut heard), ["output.devices_changed"]);
    let outputs = cx.update(|_, cx| cx.global::<MenuState>().outputs.clone());
    assert_eq!(outputs, usb);
    assert_eq!((menus, events), (1, 1), "once each");
}

/// What changes nothing has neither the menus nor the events look again:
/// a query, a paused block ticking, and a block playing on in a chapter,
/// where it is all that changes. A listener that didn't ask where blocks
/// are hears nothing.
#[gpui::test]
fn what_changes_nothing_has_no_one_look_again(cx: &mut TestAppContext) {
    let (window, mut cx) = opened(cx, "clip-chapters.mkv");
    let mut heard = TestAppContext::update(&cx, |cx| events::listen(Scope::All, false, cx));

    let before = looks(&mut cx);
    run(&mut cx, Invocation::new("app.inspect"));
    for _ in 0..3 {
        testing::tick(window, &mut cx);
        cx.run_until_parked();
    }
    assert_eq!(looked_since(before, &mut cx), (0, 0));
    assert_eq!(kinds(&mut heard), Vec::<&str>::new());

    // Playing from the start of the second chapter, told playing, then
    // nothing more for half a second of it.
    run(
        &mut cx,
        Invocation::new("block.playback.seek").with_args(json!({"time": 0.8})),
    );
    run(&mut cx, Invocation::new("block.playback.play_pause"));
    let mut told = kinds(&mut heard);
    let playing = testing::play_until(&mut cx, |_| {
        told.extend(kinds(&mut heard));
        told.contains(&"block.playback.playing")
    });
    assert!(playing, "{told:?}");
    let before = looks(&mut cx);
    testing::play_on(&mut cx, 4);
    assert_eq!(looked_since(before, &mut cx), (0, 0));
    assert_eq!(kinds(&mut heard), Vec::<&str>::new());
}

/// With someone listening, an idle app does no event work however far its
/// clock moves on: it looks only as something tells of a change. Asked
/// where blocks are, a listener hears it once, to start with.
#[gpui::test]
fn an_idle_app_looks_at_nothing_as_its_clock_moves_on(cx: &mut TestAppContext) {
    let (_, mut cx) = opened(cx, "clip.mp4");
    let mut heard = TestAppContext::update(&cx, |cx| events::listen(Scope::All, true, cx));
    assert_eq!(kinds(&mut heard), ["block.playback.position"]);

    let before = looks(&mut cx);
    for _ in 0..40 {
        cx.executor().advance_clock(Duration::from_millis(250));
        cx.run_until_parked();
    }
    assert_eq!(looked_since(before, &mut cx), (0, 0));
    assert_eq!(kinds(&mut heard), Vec::<&str>::new());
}

/// With no window open, a device found to cast to is told as it's found.
#[gpui::test]
fn a_device_found_with_no_window_open_is_told(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let fake = FakeTarget::default();
    TestAppContext::update(&cx, |cx| {
        cx.set_global(Casting::local(vec![Arc::new(fake.clone())]));
    });
    window
        .update(&mut cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    let mut heard = TestAppContext::update(&cx, |cx| events::listen(Scope::App, false, cx));

    fake.add("Living Room", Shows::Video);
    TestAppContext::update(&cx, Casting::refresh);
    cx.run_until_parked();
    assert_eq!(kinds(&mut heard), ["cast.devices_changed"]);
}
