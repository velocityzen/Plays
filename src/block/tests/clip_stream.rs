//! Clips of streams, from what their servers or Plays keep of them.

use std::cell::RefCell;
use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::super::tests::{
    begin, duration, made_folder, names_in, noted, playing as playing_source, saved,
};
use crate::api::{self, Invocation};
use crate::block::block::ab_loop::length;
use crate::block::block::tests::opened;
use crate::block::{Block, LoopPoint};
use crate::player_window::PlayerWindowHandle;
use crate::settings::{Save, Settings};
use crate::testing::{self, fixture};
use crate::time::Seconds;
use media::Source;
use media::testing::{http, stream_media};

/// A block that plays `path` of the server at `addr`, paused, in a window of
/// its own.
fn playing(
    addr: SocketAddr,
    path: &str,
    cx: &mut TestAppContext,
) -> (PlayerWindowHandle, Entity<Block>, VisualTestContext) {
    let source = Source::parse_url(&format!("http://{addr}/{path}")).unwrap();
    playing_source(source, cx)
}

/// Set A and B of `block` at these positions.
fn mark(block: &Entity<Block>, (a, b): (f64, f64), cx: &mut VisualTestContext) {
    block.update(cx, |block, cx| {
        for (point, at) in [(LoopPoint::A, a), (LoopPoint::B, b)] {
            block.set_loop_point(point, Some(Seconds(at)), cx).unwrap();
        }
    });
}

/// A copy of the folder of an HLS stream with segments of a second.
fn segments(name: &str) -> PathBuf {
    let folder = made_folder(name);
    for file in fs::read_dir(stream_media().join("hls")).unwrap() {
        let file = file.unwrap();
        fs::copy(file.path(), folder.join(file.file_name())).unwrap();
    }
    folder
}

/// Saves the part from `a` to `b` of `block` as a copy, and makes sure that it
/// has that part and plays.
#[track_caller]
fn saves_part(block: &Entity<Block>, name: &str, (a, b): (f64, f64), cx: &mut VisualTestContext) {
    let folder = made_folder(name);
    let path = folder.join("part.mp4");
    let answer = saved(json!({"path": path}), cx).unwrap();
    assert_eq!(answer["left_out"], json!(0));
    let at = |name: &str| answer[name].as_f64().unwrap();
    let (from, to) = (at("from"), at("to"));
    // From the last keyframe before it, one a second.
    assert!((a - 1.05..=a + 0.001).contains(&from), "{from} for {a}");
    assert!((b - 0.05..=b + 0.2).contains(&to), "{to} for {b}");
    assert_eq!(names_in(&folder), ["part.mp4"], "and nothing beside it");
    let note = noted(block, cx).unwrap();
    assert!(note.starts_with(&format!("Clip saved to {name}")), "{note}");
    let length = duration(block, &path, cx);
    assert!((length - (to - from)).abs() < 0.1, "{length}");
}

/// Saves the part between the points of `block`, which fails: why. No file is
/// left, and a note says it.
#[track_caller]
fn fails(block: &Entity<Block>, name: &str, cx: &mut VisualTestContext) -> String {
    let folder = made_folder(name);
    let why = saved(json!({"path": folder.join("part.mp4")}), cx).unwrap_err();
    assert_eq!(names_in(&folder), Vec::<String>::new());
    let note = noted(block, cx).unwrap();
    assert!(note.ends_with(&why), "{note}: {why}");
    assert!(block.read_with(cx, |block, _| block.clip_done().is_none()));
    why
}

#[gpui::test]
fn a_part_of_an_hls_stream_is_saved(cx: &mut TestAppContext) {
    let addr = http::serve(stream_media(), None);
    let (_, block, mut cx) = playing(addr, "hls/vod.m3u8", cx);
    mark(&block, (1.4, 2.6), &mut cx);
    saves_part(&block, "clip-hls", (1.4, 2.6), &mut cx);
}

#[gpui::test]
fn a_part_of_a_file_on_a_server_is_saved(cx: &mut TestAppContext) {
    let addr = http::serve(fixture("clip.mp4").parent().unwrap().to_owned(), None);
    let (_, block, mut cx) = playing(addr, "clip.mp4", cx);
    mark(&block, (0.5, 1.5), &mut cx);
    saves_part(&block, "clip-web", (0.5, 1.5), &mut cx);
}

/// The points are set as it plays, and its server keeps nothing.
#[gpui::test]
fn a_part_of_what_was_recorded_of_a_live_stream_is_saved(cx: &mut TestAppContext) {
    let addr = http::serve_live(stream_media().join("stream.ts"), 0.1);
    let (_, block, mut cx) = playing(addr, "live.ts", cx);
    assert!(block.read_with(&cx, |block, _| block.player().is_live()));
    let set = |point: &str, args: Value, cx: &mut VisualTestContext| {
        let set = Invocation::new(format!("block.playback.ab_loop.{point}")).with_args(args);
        TestAppContext::update(cx, |cx| api::run(set, cx)).unwrap();
        noted(&block, cx).unwrap()
    };
    assert_eq!(set("set_a", json!({"time": 0.4}), &mut cx), "A set");
    // What it plays is recorded.
    block.update(&mut cx, |block, _| block.play());
    let position = |cx: &mut VisualTestContext| block.read_with(cx, |block, _| block.position());
    assert!(testing::play_until(&mut cx, |cx| position(cx) >= 1.5));
    let b = position(&mut cx);
    let both = set("set_b", Value::Null, &mut cx);
    assert_eq!(both, format!("A and B set, {} apart", length(b - 0.4)));
    saves_part(&block, "clip-recorded", (0.4, b), &mut cx);
}

/// The part can be from before it was opened.
#[gpui::test]
fn a_part_that_the_server_of_a_live_stream_keeps_is_saved(cx: &mut TestAppContext) {
    let addr = http::serve(stream_media(), None);
    let (_, block, mut cx) = playing(addr, "hls/live.m3u8", cx);
    assert!(block.read_with(&cx, |block, _| block.player().is_live()));
    // It has one second from before that, and no more.
    mark(&block, (-1.6, 1.2), &mut cx);
    let why = fails(&block, "clip-live-over", &mut cx);
    assert_eq!(why, "the server no longer has the start of this part");
    mark(&block, (-0.8, 1.2), &mut cx);
    saves_part(&block, "clip-live-hls", (-0.8, 1.2), &mut cx);
}

#[gpui::test]
fn a_stream_with_a_piece_missing_leaves_no_file(cx: &mut TestAppContext) {
    let folder = segments("clip-missing-piece-stream");
    let (_, block, mut cx) = playing(http::serve(folder.clone(), None), "vod.m3u8", cx);
    fs::remove_file(folder.join("segment2.ts")).unwrap();
    mark(&block, (0.5, 2.8), &mut cx);
    let why = fails(&block, "clip-missing-piece", &mut cx);
    assert!(
        why.starts_with("a piece of the stream didn't come: "),
        "{why}"
    );
    // What comes before it is there.
    mark(&block, (0.2, 0.7), &mut cx);
    saves_part(&block, "clip-before-missing", (0.2, 0.7), &mut cx);
}

/// As with a link that works once.
#[gpui::test]
fn a_stream_that_does_not_come_again_leaves_no_file(cx: &mut TestAppContext) {
    let folder = segments("clip-once-stream");
    let (_, block, mut cx) = playing(http::serve(folder.clone(), None), "vod.m3u8", cx);
    fs::remove_file(folder.join("vod.m3u8")).unwrap();
    mark(&block, (0.5, 1.5), &mut cx);
    let why = fails(&block, "clip-once", &mut cx);
    assert!(
        why.starts_with("the stream didn't open a second time: "),
        "{why}"
    );
    assert!(!why.contains("vod.m3u8"), "no address: {why}");
}

#[gpui::test]
fn a_live_stream_that_nobody_keeps_gives_no_clip(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.live_recording_megabytes = 0));
    let addr = http::serve_live(stream_media().join("stream.ts"), 0.1);
    let live = Source::parse_url(&format!("http://{addr}/live.ts")).unwrap();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_sources(vec![live], cx)
        })
        .unwrap();
    let block = opened(window, &mut cx);
    // The points would be of no use, so it is said before they are set.
    let why = fails(&block, "clip-unrecorded", &mut cx);
    assert_eq!(
        why,
        "This live stream isn't recorded, so no part of it can be saved"
    );
}

/// Stopped before the server says anything.
#[gpui::test]
fn a_stream_is_not_read_again_once_its_clip_is_stopped(cx: &mut TestAppContext) {
    let addr = http::serve(stream_media(), None);
    let (_, block, mut cx) = playing(addr, "hls/vod.m3u8", cx);
    mark(&block, (0.5, 1.5), &mut cx);
    let folder = made_folder("clip-stream-stopped");
    let answering = begin(json!({"path": folder.join("part.mp4")}), &cx);
    assert!(block.update(&mut cx, |block, cx| block.stop_clip(cx)));
    cx.run_until_parked();
    assert_eq!(answering.answered(), Err("it was stopped".to_owned()));
    assert_eq!(noted(&block, &cx).unwrap(), "Stopped saving the clip");
    assert_eq!(names_in(&folder), Vec::<String>::new());
}

/// The ring goes round as the part comes, goes away for the questions, and
/// goes round again as the clip is written.
#[gpui::test]
fn it_shows_how_much_of_the_part_came_before_it_asks_anything(cx: &mut TestAppContext) {
    let addr = http::serve(stream_media(), None);
    let (_, block, mut cx) = playing(addr, "hls/vod.m3u8", cx);
    mark(&block, (0.5, 2.5), &mut cx);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let sees = Rc::clone(&seen);
    cx.update(|_, cx| {
        cx.observe(&block, move |block, cx| {
            sees.borrow_mut().push(block.read(cx).clip_done());
        })
        .detach();
    });
    let answering = begin(json!({"exact": false}), &cx);
    cx.run_until_parked();
    let fetched = seen.take();
    assert!(fetched.iter().flatten().any(|done| *done > 0.5));
    assert!(fetched.iter().flatten().is_sorted(), "{fetched:?}");
    assert_eq!(fetched.last(), Some(&None), "as it asks");
    let folder = made_folder("clip-stream-asked");
    cx.simulate_new_path_selection(|_| Some(folder.join("part.mp4")));
    cx.run_until_parked();
    assert!(seen.borrow().iter().flatten().any(|done| *done > 0.5));
    assert_ne!(answering.answered().unwrap(), Value::Null);
    assert_eq!(names_in(&folder), ["part.mp4"]);
}
