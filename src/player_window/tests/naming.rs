//! A window's title: its label, or else what its block in front is called,
//! or else, empty, the app's name.

use gpui::{TestAppContext, VisualTestContext};
use serde_json::json;

use crate::api::{self, Invocation};
use crate::testing::{self, fixture};

fn run(cx: &mut VisualTestContext, invocation: Invocation) {
    TestAppContext::update(cx, |cx| api::run(invocation, cx)).unwrap();
    cx.run_until_parked();
}

fn title(cx: &mut VisualTestContext) -> String {
    cx.run_until_parked();
    cx.window_title().unwrap_or_default()
}

#[gpui::test]
fn a_window_is_titled_after_its_block_in_front_unless_it_has_a_label(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    assert_eq!(title(&mut cx), "Plays", "nothing open");

    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4"), fixture("tone.m4a")], cx)
        })
        .unwrap();
    let started = testing::wait_until(&mut cx, |cx| testing::all_started(window, 2, cx));
    assert!(started, "they open");
    let blocks = window
        .read_with(&cx, |player_window, _| player_window.players())
        .unwrap();
    let names: Vec<String> = blocks
        .iter()
        .map(|block| block.read_with(&cx, |block, _| block.id().to_string()))
        .collect();
    assert_eq!(title(&mut cx), "clip.mp4", "the first in front");

    run(&mut cx, Invocation::new("block.focus").on_block(&names[1]));
    assert_eq!(title(&mut cx), "tone.m4a", "the other in front");

    let rename = |label| {
        Invocation::new("block.rename")
            .on_block(&names[1])
            .with_args(json!({"label": label}))
    };
    run(&mut cx, rename("Theme"));
    assert_eq!(title(&mut cx), "Theme", "as it's called");
    run(&mut cx, rename(""));
    assert_eq!(title(&mut cx), "tone.m4a");

    // Another file played in it instead.
    blocks[1].update(&mut cx, |block, cx| {
        block.play_instead(fixture("clip-subs.mkv"), cx)
    });
    assert_eq!(title(&mut cx), "clip-subs.mkv", "what it plays now");

    // A label of its own, whichever's in front.
    let label = |label| Invocation::new("window.rename").with_args(json!({"label": label}));
    run(&mut cx, label("Den"));
    assert_eq!(title(&mut cx), "Den");
    run(&mut cx, Invocation::new("block.focus").on_block(&names[0]));
    assert_eq!(title(&mut cx), "Den", "its label still");
    run(&mut cx, label(""));
    assert_eq!(title(&mut cx), "clip.mp4", "none, the block in front's");

    run(&mut cx, Invocation::new("block.close_all"));
    assert_eq!(title(&mut cx), "Plays", "nothing open again");
}
