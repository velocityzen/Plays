//! The events told for what windows and blocks do, as the UI and commands
//! do it: each once, in order.

use std::sync::Arc;

use futures::channel::mpsc::UnboundedReceiver;
use gpui::{TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::open;
use crate::api::events::{self, Event, POSITION_EVERY, Scope};
use crate::api::{self, Invocation};
use crate::audio::AudioEngine;
use crate::cast::fake::FakeTarget;
use crate::cast::{Casting, Shows};
use crate::id::Id;
use crate::player_window::PlayerWindow;
use crate::player_window::PlayerWindowHandle;
use crate::settings::{Save, Settings};
use crate::testing::{self, click, wait_until};
use media::output::DeviceInfo;
use ui::theme::layout::WINDOW_SIZE;

fn listen(cx: &mut VisualTestContext, scope: Scope, positions: bool) -> UnboundedReceiver<Event> {
    TestAppContext::update(cx, |cx| events::listen(scope, positions, cx))
}

/// Let what changed be told, as it tells of it.
fn look(cx: &mut VisualTestContext) {
    cx.run_until_parked();
}

/// What `listener` has been told since last asked, by type.
fn kinds(listener: &mut UnboundedReceiver<Event>) -> Vec<&'static str> {
    told(listener).iter().map(|event| event.kind).collect()
}

fn told(listener: &mut UnboundedReceiver<Event>) -> Vec<Event> {
    std::iter::from_fn(|| listener.try_recv().ok()).collect()
}

/// Run `invocation` as a deferred command does, outside the window's
/// update; what it changed is looked for once it has settled.
fn run(cx: &mut VisualTestContext, invocation: Invocation) -> Value {
    let done = TestAppContext::update(cx, |cx| api::run(invocation, cx)).unwrap();
    cx.run_until_parked();
    done
}

fn window_id(window: PlayerWindowHandle, cx: &VisualTestContext) -> Id {
    window
        .read_with(cx, |player_window, _| player_window.id())
        .unwrap()
}

fn block_id(window: PlayerWindowHandle, cx: &VisualTestContext) -> Id {
    window
        .read_with(cx, |player_window, cx| {
            player_window.blocks()[0].read(cx).id()
        })
        .unwrap()
}

/// What `heard` told, but the subtitle file beside clip.mp4, clip.srt,
/// told turned on once it's found and picked, as its block ticks: after it
/// opened, before it plays or after, as fast as the machine finds it; or
/// not at all, found as it opened.
fn without_found_subtitles<'a>(heard: &[&'a str]) -> Vec<&'a str> {
    let found = ["block.playback.track_changed", "block.subtitles.on"];
    let (subtitles, rest): (Vec<&str>, Vec<&str>) =
        heard.iter().partition(|kind| found.contains(kind));
    assert!(subtitles.is_empty() || subtitles == found, "{heard:?}");
    let opened = heard
        .iter()
        .position(|&kind| kind == "block.playback.opened");
    assert!(
        subtitles.is_empty() || heard.iter().position(|&kind| kind == found[0]) > opened,
        "after it opened: {heard:?}"
    );
    rest
}

#[gpui::test]
fn a_block_opened_renamed_and_its_window_full_screen_and_video_only_are_told_once_in_order(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    let w = window_id(window, &cx);
    let mut all = listen(&mut cx, Scope::All, false);
    let mut app = listen(&mut cx, Scope::App, false);

    // Dropped on the window, as Finder does.
    open(window, &mut cx, &["clip.mp4"], true);
    look(&mut cx);
    let t = block_id(window, &cx);
    let opened = told(&mut all);
    let heard: Vec<&str> = opened.iter().map(|event| event.kind).collect();
    assert_eq!(
        without_found_subtitles(&heard),
        [
            "block.created",
            "window.layout_changed",
            "block.active_changed",
            "block.playback.opened",
            "block.playback.playing",
        ],
        "{heard:?}"
    );
    let opened = &opened[3];
    assert_eq!(opened.payload["block_id"], json!(t.to_string()));
    assert_eq!(opened.payload["title"], json!("clip.mp4"));
    assert!(opened.payload["duration"].as_f64().unwrap() > 0.0);
    assert!(kinds(&mut app).is_empty(), "a window's own");
    look(&mut cx);
    assert!(kinds(&mut all).is_empty(), "told once");

    run(
        &mut cx,
        Invocation::new("block.rename").with_args(json!({"label": "left"})),
    );
    run(
        &mut cx,
        Invocation::new("window.rename").with_args(json!({"label": "news"})),
    );
    run(&mut cx, Invocation::new("window.full_screen.toggle"));
    let said: Vec<(&str, Value)> = told(&mut all)
        .into_iter()
        .map(|event| (event.kind, event.payload))
        .collect();
    let (w, t) = (w.to_string(), t.to_string());
    assert_eq!(
        said,
        [
            (
                "app.command_run",
                json!({"command": "block.rename", "source": "ui", "args": {"label": "left"}})
            ),
            (
                "block.label_changed",
                json!({
                    "window_id": w,
                    "window_title": "left",
                    "block_id": t,
                    "block_title": "left",
                    "label": "left",
                })
            ),
            (
                "app.command_run",
                json!({"command": "window.rename", "source": "ui", "args": {"label": "news"}})
            ),
            (
                "window.label_changed",
                json!({"window_id": w, "window_title": "news", "label": "news"})
            ),
            (
                "app.command_run",
                json!({"command": "window.full_screen.toggle", "source": "ui"})
            ),
            (
                "window.full_screen.on",
                json!({"window_id": w, "window_title": "news"})
            ),
        ]
    );
    assert_eq!(
        kinds(&mut app),
        [
            "app.command_run",
            "app.command_run",
            "window.label_changed",
            "app.command_run"
        ],
        "the app's: commands, and windows' names"
    );
    run(&mut cx, Invocation::new("window.full_screen.toggle"));
    assert_eq!(
        kinds(&mut all),
        ["app.command_run", "window.full_screen.off"]
    );
    assert_eq!(kinds(&mut app), ["app.command_run"]);

    // Video only, and back.
    for told_now in ["window.video_only.on", "window.video_only.off"] {
        run(&mut cx, Invocation::new("window.video_only.toggle"));
        assert_eq!(kinds(&mut all), ["app.command_run", told_now]);
    }
}

#[gpui::test]
fn a_block_moved_to_a_window_of_its_own_and_the_window_closed_are_told_in_order(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "tone.m4a"], true);
    let (w, t) = (window_id(window, &cx), block_id(window, &cx));
    let mut all = listen(&mut cx, Scope::All, false);
    let mut app = listen(&mut cx, Scope::App, false);
    let mut first = listen(&mut cx, Scope::Window(w), false);

    // To a window of its own, where it plays on, the other staying.
    run(&mut cx, Invocation::new("block.move_to_new_window"));
    let moved = told(&mut all);
    assert_eq!(
        moved.iter().map(|event| event.kind).collect::<Vec<_>>(),
        [
            "app.command_run",
            "window.created",
            "window.layout_changed",
            "block.active_changed",
            "block.moved",
            "window.layout_changed",
            "block.active_changed",
        ]
    );
    let x = moved[1].payload["window_id"].clone();
    assert_ne!(x, json!(w.to_string()));
    assert_eq!(
        moved[4].payload,
        json!({
            "window_id": x,
            "window_title": "clip.mp4",
            "block_id": t.to_string(),
            "block_title": "clip.mp4",
            "from_window_id": w.to_string(),
            "from_window_title": "clip.mp4",
        })
    );
    assert_eq!(kinds(&mut app), ["app.command_run", "window.created"]);
    assert_eq!(
        kinds(&mut first),
        [
            "window.layout_changed",
            "block.active_changed",
            "block.moved"
        ],
        "the window it left hears it go"
    );

    let x = x.as_str().unwrap();
    run(&mut cx, Invocation::new("window.focus").in_window(x));
    let front = told(&mut app);
    assert_eq!(front.len(), 2, "{front:?}");
    assert_eq!(front[1].kind, "window.active_changed");
    assert_eq!(
        front[1].payload,
        json!({"window_id": x, "window_title": "clip.mp4"})
    );
    assert_eq!(
        kinds(&mut all),
        ["app.command_run", "window.active_changed"]
    );
    assert_eq!(
        kinds(&mut first),
        Vec::<&str>::new(),
        "another window in front isn't this one's"
    );

    // Closed, the one before it is in front again.
    run(&mut cx, Invocation::new("window.close").in_window(x));
    look(&mut cx);
    assert_eq!(
        kinds(&mut all),
        [
            "app.command_run",
            "block.closed",
            "window.closed",
            "window.active_changed",
        ]
    );
    let closed = told(&mut app);
    assert_eq!(
        closed.iter().map(|event| event.kind).collect::<Vec<_>>(),
        ["app.command_run", "window.closed", "window.active_changed"]
    );
    assert_eq!(
        closed[2].payload,
        json!({"window_id": w.to_string(), "window_title": "tone.m4a"})
    );
    assert_eq!(kinds(&mut first), ["window.active_changed"]);
}

#[gpui::test]
fn a_window_its_last_block_left_is_told_closed_after_the_block_moved(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], true);
    let w = window_id(window, &cx);
    let mut all = listen(&mut cx, Scope::All, false);
    let mut first = listen(&mut cx, Scope::Window(w), false);

    run(&mut cx, Invocation::new("block.move_to_new_window"));
    let moved = told(&mut all);
    assert_eq!(
        moved.iter().map(|event| event.kind).collect::<Vec<_>>(),
        [
            "app.command_run",
            "window.created",
            "block.moved",
            "window.layout_changed",
            "block.active_changed",
            "window.closed",
            "window.active_changed",
        ]
    );
    let x = moved[1].payload["window_id"].clone();
    assert_eq!(
        moved[5].payload,
        json!({"window_id": w.to_string(), "window_title": "clip.mp4"}),
        "the window it left"
    );
    assert_eq!(moved[6].payload["window_id"], x, "the new one in front");
    assert_eq!(
        kinds(&mut first),
        ["block.moved", "window.closed"],
        "the window it left hears it go, then closes"
    );
}

#[gpui::test]
fn a_block_maximized_is_told_as_the_layout_changes(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    // Started before it's listened to, so no zoom's draw starts them, told
    // with the zoom after it.
    open(window, &mut cx, &["clip.mp4", "clip-chapters.mkv"], true);
    let w = window_id(window, &cx);
    let mut heard = listen(&mut cx, Scope::Window(w), false);
    let t = block_id(window, &cx).to_string();

    // The layout's events alone: the two-second clip may end meanwhile on
    // a busy machine.
    let layout = |heard: &mut UnboundedReceiver<Event>| {
        let told = told(heard);
        let layout: Vec<Value> = told
            .iter()
            .filter(|event| event.kind == "window.layout_changed")
            .map(|event| event.payload["maximized"].clone())
            .collect();
        assert_eq!(layout.len(), 1, "{told:?}");
        layout[0].clone()
    };
    run(&mut cx, Invocation::new("block.zoom").on_block("1"));
    assert_eq!(layout(&mut heard), json!(t));
    run(&mut cx, Invocation::new("block.zoom").on_block("1"));
    assert_eq!(layout(&mut heard), Value::Null);
}

#[gpui::test]
fn a_file_set_to_play_is_told_playing_once_it_moves_where_it_is_then(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    // Paused as it opens: played, it would have moved before it's listened
    // to, once its frames are decoded and the window draws them, and be
    // seen playing already.
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.autoplay = false));
    open(window, &mut cx, &["clip.mp4"], false);
    let w = window_id(window, &cx);
    let mut heard = listen(&mut cx, Scope::Window(w), false);
    // Sought, and set to play, at once: told sought as the commands
    // finish, and playing once it has moved, as it ticks: as the window
    // draws, if what it plays from is decoded by then, or later.
    let inspected = TestAppContext::update(&cx, |cx| {
        let seek = Invocation::new("block.playback.seek").with_args(json!({"time": 1.0}));
        api::run(seek, cx).unwrap();
        api::run(Invocation::new("block.playback.play"), cx).unwrap();
        api::run(Invocation::new("block.inspect"), cx).unwrap()
    });
    assert_eq!(
        (&inspected["playing"], &inspected["buffering"]),
        (&json!(true), &json!(true)),
        "set to play, and waiting"
    );

    wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    look(&mut cx);
    let told = told(&mut heard);
    assert_eq!(
        told.iter().map(|event| event.kind).collect::<Vec<_>>(),
        ["block.playback.seeked", "block.playback.playing"]
    );
    let time = told[1].payload["time"].as_f64().unwrap();
    assert!(
        (1.0..1.1).contains(&time),
        "from where it was sought: {time}"
    );
}

#[gpui::test]
fn how_a_file_plays_is_told_for_its_controls_and_commands(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip-chapters.mkv"], true);
    let w = window_id(window, &cx);
    let mut heard = listen(&mut cx, Scope::Window(w), false);
    let mut elsewhere = listen(&mut cx, Scope::Window(Id::next()), false);

    run(&mut cx, Invocation::new("block.playback.play_pause"));
    assert_eq!(
        kinds(&mut heard),
        ["block.playback.paused"],
        "not the command: the app's"
    );
    // Its play button sends the command once the click is handled.
    click(&mut cx, "play");
    look(&mut cx);
    assert_eq!(kinds(&mut heard), ["block.playback.playing"]);
    // Paused, not toggled: a busy machine may have played the clip's two
    // seconds to the end by now, which a toggle would play again.
    run(&mut cx, Invocation::new("block.playback.pause"));
    kinds(&mut heard);

    run(
        &mut cx,
        Invocation::new("block.playback.seek").with_args(json!({"time": 0.5})),
    );
    let sought = told(&mut heard);
    assert_eq!(sought.len(), 1);
    assert_eq!(sought[0].kind, "block.playback.seeked");
    // Its time in seconds, how far through from 0 to 1, and the frame at
    // 25 a second.
    assert_eq!(sought[0].payload["time"], json!(0.5));
    assert_eq!(sought[0].payload["position"], json!(0.5 / 2.021));
    assert_eq!(sought[0].payload["frame"], json!(12));
    // A step back from there goes to the start; a frame on, once one
    // shows, past it.
    run(&mut cx, Invocation::new("block.playback.seek_backward"));
    let back = told(&mut heard);
    assert_eq!(back.len(), 1, "{back:?}");
    let start = json!({"position": 0.0, "time": 0.0, "frame": 0});
    assert_eq!(back[0].payload["position"], start["position"]);
    assert_eq!(back[0].payload["time"], start["time"]);
    assert_eq!(back[0].payload["frame"], start["frame"]);
    let shown = testing::play_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, cx| {
                player_window.blocks()[0]
                    .read(cx)
                    .player()
                    .frame_pts()
                    .is_some()
            })
            .unwrap()
    });
    assert!(shown, "no frame showed");
    run(&mut cx, Invocation::new("block.playback.next_frame"));
    let stepped = told(&mut heard);
    assert_eq!(
        stepped.iter().map(|event| event.kind).collect::<Vec<_>>(),
        ["block.playback.seeked"]
    );
    assert_eq!(stepped[0].payload["frame"], json!(1), "{stepped:?}");
    assert!(stepped[0].payload["position"].as_f64().unwrap() > 0.0);

    run(
        &mut cx,
        Invocation::new("block.audio.set_volume").with_args(json!({"volume": 40})),
    );
    run(&mut cx, Invocation::new("block.audio.mute.toggle"));
    let volumes: Vec<Value> = told(&mut heard)
        .into_iter()
        .map(|event| json!([event.kind, event.payload["volume"]]))
        .collect();
    assert_eq!(
        volumes,
        [
            json!(["block.audio.volume_changed", 40.0]),
            json!(["block.audio.mute.on", null]),
        ]
    );

    run(
        &mut cx,
        Invocation::new("block.playback.go_to_chapter").with_args(json!({"number": 2})),
    );
    let chapter = told(&mut heard);
    assert_eq!(
        chapter.iter().map(|event| event.kind).collect::<Vec<_>>(),
        ["block.playback.seeked", "block.playback.chapter_changed"]
    );
    assert_eq!(chapter[1].payload["chapter"], json!(2));
    assert!(
        kinds(&mut elsewhere).is_empty(),
        "another window's hear none"
    );
}

/// Played to its end, a file says so, not that it paused.
#[gpui::test]
fn a_file_played_to_its_end_is_told_ended_not_paused(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip-chapters.mkv"], true);
    let w = window_id(window, &cx);
    let mut heard = listen(&mut cx, Scope::Window(w), false);
    run(&mut cx, Invocation::new("block.playback.play_pause"));
    assert_eq!(kinds(&mut heard), ["block.playback.paused"]);

    let duration = run(&mut cx, Invocation::new("block.inspect"))["duration"]
        .as_f64()
        .unwrap();
    // Half a second from its end, in its last chapter, told as it ticks
    // with no one looking.
    run(
        &mut cx,
        Invocation::new("block.playback.seek").with_args(json!({"time": duration - 0.5})),
    );
    run(&mut cx, Invocation::new("block.playback.play_pause"));
    let mut heard_kinds = Vec::new();
    let ended = testing::play_until(&mut cx, |_| {
        heard_kinds.extend(kinds(&mut heard));
        heard_kinds.contains(&"block.playback.ended")
    });
    assert!(ended, "it didn't play to its end: {heard_kinds:?}");
    assert_eq!(
        heard_kinds,
        [
            "block.playback.seeked",
            "block.playback.chapter_changed",
            "block.playback.playing",
            "block.playback.ended"
        ]
    );
}

#[gpui::test]
fn positions_are_told_only_to_those_who_ask_once_a_second_at_most(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], true);
    let mut asked = listen(&mut cx, Scope::All, true);
    let mut not_asked = listen(&mut cx, Scope::All, false);
    // Each in seconds, with how far through it is and the frame.
    let positions = |listener: &mut UnboundedReceiver<Event>| -> Vec<f64> {
        told(listener)
            .into_iter()
            .filter(|event| event.kind == "block.playback.position")
            .map(|event| {
                let payload = &event.payload;
                let time = payload["time"].as_f64().unwrap();
                assert_eq!(payload["duration"], json!(2.0), "{payload}");
                assert_eq!(payload["position"], json!(time / 2.0), "{payload}");
                assert_eq!(payload["frame"], json!((time * 25.0) as u64), "{payload}");
                time
            })
            .collect()
    };

    look(&mut cx);
    let first = positions(&mut asked);
    assert_eq!(first.len(), 1, "where it is, to start with");
    look(&mut cx);
    assert!(positions(&mut asked).is_empty(), "not again so soon");

    // As it plays, told as it ticks: each a second or more after the
    // last, on the app's clock.
    let mut at = Vec::new();
    let mut steps = 0;
    let played = testing::play_until(&mut cx, |_| {
        steps += 1;
        for position in positions(&mut asked) {
            at.push((testing::STEP * steps, position));
        }
        at.len() == 2
    });
    assert!(played, "told {at:?}");
    assert!(
        at[0].1 > first[0] && at[1].1 > at[0].1,
        "{first:?}, then {at:?}"
    );
    assert!(at[0].0 >= POSITION_EVERY, "{at:?}");
    assert!(at[1].0 - at[0].0 >= POSITION_EVERY, "{at:?}");
    assert!(positions(&mut not_asked).is_empty());

    // Paused, it stays where it is: told once more at most. Not a toggle,
    // as the clip may have played to its end by now, and would play again.
    run(&mut cx, Invocation::new("block.playback.pause"));
    let mut after = Vec::new();
    testing::play_until(&mut cx, |_| {
        after.extend(positions(&mut asked));
        false
    });
    assert!(after.len() <= 1, "{after:?}");
}

#[gpui::test]
fn sound_alone_is_told_with_no_frame(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["tone.m4a"], false);
    let mut heard = listen(&mut cx, Scope::All, false);
    run(
        &mut cx,
        Invocation::new("block.playback.seek").with_args(json!({"time": 0.5})),
    );
    let sought = told(&mut heard);
    let sought = sought
        .iter()
        .find(|event| event.kind == "block.playback.seeked")
        .unwrap();
    assert_eq!(sought.payload["time"], json!(0.5));
    assert!(sought.payload["position"].as_f64().unwrap() > 0.0);
    assert_eq!(sought.payload["frame"], Value::Null, "{sought:?}");
}

#[gpui::test]
fn outputs_devices_and_casts_are_told_as_found_and_started(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let fake = FakeTarget::default();
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
    open(window, &mut cx, &["clip.mp4"], true);
    let mut all = listen(&mut cx, Scope::All, false);

    let tv = fake.add("Living Room", Shows::Video);
    cx.update(|_, cx| {
        Casting::refresh(cx);
        AudioEngine::set_devices(
            vec![DeviceInfo {
                id: "speakers".into(),
                name: "Speakers".into(),
                bluetooth: false,
                built_in_speakers: false,
            }],
            cx,
        );
    });
    cx.run_until_parked();
    let found = told(&mut all);
    assert_eq!(
        found.iter().map(|event| event.kind).collect::<Vec<_>>(),
        ["output.devices_changed", "cast.devices_changed"]
    );
    assert_eq!(
        found[0].payload["outputs"],
        json!([{"id": "speakers", "name": "Speakers", "kind": null}])
    );
    assert_eq!(
        found[1].payload["devices"][tv.kind.name()][0]["name"],
        json!("Living Room")
    );

    run(
        &mut cx,
        Invocation::new("cast.to").with_args(json!({"device": tv.id})),
    );
    let started = told(&mut all);
    let kinds_of = |events: &[Event]| events.iter().map(|event| event.kind).collect::<Vec<_>>();
    assert!(
        kinds_of(&started).contains(&"cast.started"),
        "{:?}",
        kinds_of(&started)
    );
    let cast = started
        .iter()
        .find(|event| event.kind == "cast.started")
        .unwrap();
    assert_eq!(cast.payload["device"]["name"], json!("Living Room"));

    run(&mut cx, Invocation::new("cast.stop"));
    let ended = told(&mut all);
    assert_eq!(
        ended
            .iter()
            .filter(|event| event.kind.starts_with("cast."))
            .map(|event| event.kind)
            .collect::<Vec<_>>(),
        ["cast.ended"]
    );
}

#[gpui::test]
fn tracks_and_a_file_opened_in_place_of_another_are_told_as_they_change(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip-subs.mkv"], false);
    let mut heard = listen(&mut cx, Scope::All, false);
    let subtitles = |number: Option<u64>| {
        Invocation::new("block.subtitles.select_track").with_args(match number {
            Some(number) => json!({"number": number}),
            None => json!({}),
        })
    };

    run(&mut cx, subtitles(None));
    run(&mut cx, subtitles(Some(1)));
    run(&mut cx, subtitles(None));
    let tracks: Vec<Value> = told(&mut heard)
        .into_iter()
        .filter(|event| event.kind == "block.playback.track_changed")
        .map(|event| json!([event.payload["kind"], event.payload["track"]]))
        .collect();
    assert!(
        tracks.ends_with(&[json!(["subtitles", 1]), json!(["subtitles", null])]),
        "{tracks:?}"
    );
    assert!(tracks.len() <= 3, "{tracks:?}");

    // The next file in the folder, in the same block: it opens, as itself.
    run(&mut cx, Invocation::new("block.playback.next_file"));
    let inspect = |cx: &mut VisualTestContext| {
        TestAppContext::update(cx, |cx| api::run(Invocation::new("block.inspect"), cx)).unwrap()
    };
    let next = testing::play_until(&mut cx, |cx| {
        let inspected = inspect(cx);
        inspected["title"] != json!("clip-subs.mkv") && inspected["duration"].is_number()
    });
    assert!(next, "the next file didn't open");
    look(&mut cx);
    let opened = told(&mut heard);
    let kinds: Vec<&str> = opened.iter().map(|event| event.kind).collect();
    assert_eq!(
        kinds
            .iter()
            .filter(|&&kind| kind == "block.playback.opened")
            .count(),
        1,
        "{kinds:?}"
    );
    let at = kinds
        .iter()
        .position(|&kind| kind == "block.playback.opened")
        .unwrap();
    assert_eq!(opened[at].payload["title"], json!("clip.mp4"));
    assert!(
        !kinds.contains(&"block.playback.track_changed") && !kinds.contains(&"block.created"),
        "the same block, its tracks as the file has them: {kinds:?}"
    );

    // Opened in place by no command, and known before it ticks, with the
    // clock still: told as another file still, as it ticks.
    let view = window
        .read_with(&cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap();
    view.update(&mut cx, |view, cx| view.open_neighbor(-1, cx));
    wait_until(&mut cx, |cx| {
        let inspected = cx
            .update(|cx| api::run(Invocation::new("block.inspect"), cx))
            .unwrap();
        inspected["title"] == json!("clip-subs.mkv") && inspected["duration"].is_number()
    });
    let mut opened = Vec::new();
    let heard_opened = testing::play_until(&mut cx, |_| {
        let told = told(&mut heard).into_iter();
        opened.extend(told.filter(|event| event.kind == "block.playback.opened"));
        !opened.is_empty()
    });
    assert!(heard_opened, "not told");
    testing::play_on(&mut cx, 5);
    opened.extend(
        told(&mut heard)
            .into_iter()
            .filter(|event| event.kind == "block.playback.opened"),
    );
    assert_eq!(opened.len(), 1, "{opened:?}");
    assert_eq!(opened[0].payload["title"], json!("clip-subs.mkv"));
}

#[gpui::test]
fn a_file_that_cant_open_is_told_so_and_where_it_is_isnt(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let mut heard = listen(&mut cx, Scope::All, true);
    let broken = std::env::temp_dir().join(format!("plays-broken-{}.mp4", Id::next()));
    std::fs::write(&broken, b"not a video, nor anything else").unwrap();

    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![broken.clone()], cx);
        })
        .unwrap();
    // Till it's told, not till its player has the error, which is there before
    // the block ticks and tells of it.
    let mut events = Vec::new();
    let failed = testing::play_until(&mut cx, |_| {
        events.extend(told(&mut heard));
        (events.iter()).any(|event| event.kind == "block.playback.open_failed")
    });
    std::fs::remove_file(&broken).ok();
    assert!(failed, "not told: {events:?}");
    look(&mut cx);
    events.extend(told(&mut heard));
    assert_eq!(
        events.iter().map(|event| event.kind).collect::<Vec<_>>(),
        [
            "block.created",
            "window.layout_changed",
            "block.active_changed",
            "block.playback.open_failed",
        ]
    );
    assert!(!events[3].payload["error"].as_str().unwrap().is_empty());
}

#[gpui::test]
fn as_the_app_quits_each_window_is_told_closing_then_quit_to_everyone(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    // No one listening, nothing to tell.
    TestAppContext::update(&cx, events::quit);
    open(window, &mut cx, &["clip.mp4"], true);
    let (w, t) = (window_id(window, &cx), block_id(window, &cx));
    let mut all = listen(&mut cx, Scope::All, false);
    let mut app = listen(&mut cx, Scope::App, false);
    let mut first = listen(&mut cx, Scope::Window(w), false);
    // Another, told opening as it opens, then closing.
    let other = cx
        .update(|_, cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .unwrap();
    cx.run_until_parked();
    let x = window_id(other, &cx);
    let mut second = listen(&mut cx, Scope::Window(x), false);
    let block = window
        .read_with(&cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap();

    // Labeled by no command as the app quits, not looked at yet: told
    // before it closes.
    TestAppContext::update(&cx, |cx| {
        block.update(cx, |block, cx| block.set_label(Some("news".into()), cx));
        events::quit(cx);
    });
    let quitting = told(&mut all);
    assert_eq!(
        quitting.iter().map(|event| event.kind).collect::<Vec<_>>(),
        [
            "window.created",
            "block.label_changed",
            "block.closed",
            "window.closed",
            "window.closed",
            "window.active_changed",
            "app.quit",
        ]
    );
    let w = w.to_string();
    assert_eq!(quitting[1].payload["label"], json!("news"));
    assert_eq!(
        quitting[2].payload,
        json!({
            "window_id": w,
            "window_title": "news",
            "block_id": t.to_string(),
            "block_title": "news",
        })
    );
    assert_eq!(
        quitting[4].payload,
        json!({"window_id": x.to_string(), "window_title": "Plays"})
    );
    assert_eq!(
        quitting[5].payload,
        json!({"window_id": null, "window_title": null}),
        "none in front"
    );
    assert_eq!(quitting[6].payload, json!({}));
    assert_eq!(
        kinds(&mut app),
        [
            "window.created",
            "window.closed",
            "window.closed",
            "window.active_changed",
            "app.quit",
        ]
    );
    assert_eq!(
        kinds(&mut first),
        [
            "block.label_changed",
            "block.closed",
            "window.closed",
            "app.quit"
        ],
        "its own closing, and quit"
    );
    assert_eq!(kinds(&mut second), ["window.closed", "app.quit"]);
}
