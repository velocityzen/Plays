//! The caches of the players open, cleared.

use gpui::{TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::*;
use crate::api::{self, Invocation};
use crate::player_window::PlayerWindowHandle;
use crate::testing;

/// The cache of the first player in `window`.
fn cache(window: PlayerWindowHandle, cx: &mut VisualTestContext) -> Arc<FrameCache> {
    window
        .read_with(cx, |player_window, cx| {
            player_window.players()[0].read(cx).player().frame_cache()
        })
        .unwrap()
}

/// Run `invocation` from the app, not inside a window's update, for a
/// block's command to find its window.
fn run(cx: &mut VisualTestContext, invocation: Invocation) -> Result<Value, api::Error> {
    TestAppContext::update(cx, |cx| api::run(invocation, cx))
}

/// Paused at `time`, once a frame there is kept.
fn paused_at(window: PlayerWindowHandle, time: f64, cx: &mut VisualTestContext) {
    let seek = Invocation::new("block.playback.seek").with_args(json!({ "time": time }));
    run(cx, seek).unwrap();
    let kept = cache(window, cx);
    testing::wait_until(cx, |_| !kept.is_empty());
}

#[gpui::test]
fn the_frames_a_paused_player_keeps_go_and_it_keeps_them_again(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![testing::fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    run(&mut cx, Invocation::new("block.playback.pause")).unwrap();
    paused_at(window, 1.0, &mut cx);
    let kept = cache(window, &mut cx);

    assert_eq!(
        run(&mut cx, Invocation::new("app.caches.clear")),
        Ok(Value::Null)
    );
    cx.run_until_parked();
    assert!(kept.is_empty(), "{} kept", kept.len());
    assert_eq!(kept.used(), 0);
    assert!(kept.takes(), "paused, it keeps frames still");
    paused_at(window, 2.0, &mut cx);
}

#[gpui::test]
fn with_no_player_open_there_is_nothing_to_clear(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    assert!(cx.update(|_, cx| frame_caches(cx)).is_empty());
    assert_eq!(
        run(&mut cx, Invocation::new("app.caches.clear")),
        Ok(Value::Null)
    );
    cx.run_until_parked();
}
