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
            player_window.all_blocks()[0]
                .read(cx)
                .player()
                .frame_cache()
        })
        .unwrap()
        .expect("joined")
}

/// Run `invocation` from the app, not inside a window's update, for a
/// block's command to find its window.
fn run(cx: &mut VisualTestContext, invocation: Invocation) -> Result<Value, api::Error> {
    TestAppContext::update(cx, |cx| api::run(invocation, cx))
}

/// Paused at `time`, once it has kept all it keeps there: its decoder has
/// queued every frame from there to the end, which needs `time` near the
/// end, and its prefetching has filled around it. A frame kept is not
/// enough: the decoder still queues those after it, and prefetching
/// around where it paused before goes on, each keeping frames.
fn paused_at(window: PlayerWindowHandle, time: f64, cx: &mut VisualTestContext) {
    let seek = Invocation::new("block.playback.seek").with_args(json!({ "time": time }));
    run(cx, seek).unwrap();
    testing::wait_until(cx, |cx| {
        testing::tick(window, cx);
        window
            .read_with(cx, |player_window, cx| {
                player_window.all_blocks()[0]
                    .read(cx)
                    .player()
                    .kept_all_to_the_end()
            })
            .unwrap()
    });
}

#[gpui::test]
fn the_frames_a_paused_player_keeps_go_and_it_keeps_them_again(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![testing::fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    run(&mut cx, Invocation::new("block.playback.pause")).unwrap();
    // From here, the last 13 frames of the clip's two seconds: fewer than
    // its decoder queues.
    paused_at(window, 1.5, &mut cx);
    let kept = cache(window, &mut cx);
    assert!(!kept.is_empty(), "kept while paused");

    assert_eq!(
        run(&mut cx, Invocation::new("app.caches.clear")),
        Ok(Value::Null)
    );
    cx.run_until_parked();
    assert!(kept.is_empty(), "{} kept", kept.len());
    assert_eq!(kept.used(), 0);
    assert!(kept.takes(), "paused, it keeps frames still");
    paused_at(window, 1.8, &mut cx);
    assert!(!kept.is_empty(), "kept again");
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
