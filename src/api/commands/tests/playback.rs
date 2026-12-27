use gpui::{TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use crate::api::{self, Error, Invocation, Target};
use crate::settings::Settings;
use crate::testing::{self, fixture};

#[gpui::test]
fn the_countdown_to_the_next_episode_is_shown_and_hidden(cx: &mut TestAppContext) {
    let (_, cx) = testing::start(cx);
    let run = |command: &str| {
        let ran = TestAppContext::update(&cx, |cx| api::run(Invocation::new(command), cx));
        assert!(ran.is_ok(), "{command}: {ran:?}");
        TestAppContext::update(&cx, |cx| {
            let state = api::state("app.next_episode_countdown.toggle", &Target::default(), cx);
            let on = cx.global::<Settings>().next_episode_countdown;
            assert_eq!(state.ok(), Some(json!(on)), "says it as it is");
            on
        })
    };
    assert!(
        !run("app.next_episode_countdown.toggle"),
        "on by default, then off"
    );
    assert!(!run("app.next_episode_countdown.off"), "off still");
    assert!(run("app.next_episode_countdown.on"));
    assert!(run("app.next_episode_countdown.on"), "on still");
    assert!(!run("app.next_episode_countdown.off"));
    assert!(run("app.next_episode_countdown.toggle"));
}

/// A time to seek to is a number of seconds from the start: one that
/// isn't a number, or is before the start, is refused, and the block
/// stays where it is.
#[gpui::test]
fn a_block_seeks_to_a_number_of_seconds_and_to_nothing_else(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    let seeks = |cx: &VisualTestContext| {
        block.read_with(cx, |block, _| {
            let seen = block.seen();
            (seen.seeks, seen.sought)
        })
    };
    let seek = |time: Value, cx: &mut VisualTestContext| {
        let seek = Invocation::new("block.playback.seek").with_args(json!({ "time": time }));
        TestAppContext::update(cx, |cx| api::run(seek, cx))
    };
    let (before, _) = seeks(&cx);
    assert!(seek(json!(1.5), &mut cx).is_ok());
    assert_eq!(seeks(&cx), (before + 1, 1.5));

    let refused = |why: &str| Err(Error::bad_args("block.playback.seek", why));
    for time in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            seek(json!(time), &mut cx),
            refused("time is a number"),
            "{time}"
        );
    }
    assert_eq!(seek(json!(-0.5), &mut cx), refused("time is at least 0"));
    assert_eq!(seeks(&cx), (before + 1, 1.5), "where it was");
}
