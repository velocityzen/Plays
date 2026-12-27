//! A window's title: its label, or else what its block in front is called,
//! or else, empty, the app's name.

use gpui::{ClipboardItem, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use crate::api::{self, Error, Invocation};
use crate::testing::{self, fixture, press, shows};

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
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 2, cx));
    let blocks = window
        .read_with(&cx, |player_window, _| player_window.all_blocks())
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

/// A label with a null character in it, which no title on Wayland can have,
/// is taken for neither a window nor a block, given or typed in the sheet
/// that asks for one: each keeps what it's called.
#[gpui::test]
fn a_label_with_a_null_character_is_refused(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));

    // The block's first, as the window's title shows a label of its own.
    for (command, sheet, error) in [
        ("block.rename", "rename-block", "rename-block-error"),
        ("window.rename", "rename-window", "rename-window-error"),
    ] {
        run(
            &mut cx,
            Invocation::new(command).with_args(json!({"label": "Den"})),
        );
        for label in ["\0", "a\0b", " Hall\0 "] {
            let given = Invocation::new(command).with_args(json!({"label": label}));
            let refused = TestAppContext::update(&cx, |cx| api::run(given, cx));
            let why = "a label can't have a null character in it";
            assert_eq!(refused, Err(Error::bad_args(command, why)), "{label:?}");
            assert_eq!(title(&mut cx), "Den", "{command}: {label:?}");
        }

        run(&mut cx, Invocation::new(command).with_args(Value::Null));
        assert!(shows(&mut cx, sheet), "{command} asks");
        cx.write_to_clipboard(ClipboardItem::new_string("Hall\0".to_owned()));
        press(&mut cx, "secondary-v enter");
        cx.run_until_parked();
        assert!(shows(&mut cx, error), "{command} says why not");
        assert!(shows(&mut cx, sheet), "{command} asks again");
        assert_eq!(title(&mut cx), "Den", "{command}: typed");

        press(&mut cx, "secondary-a");
        cx.simulate_input("Hall");
        press(&mut cx, "enter");
        cx.run_until_parked();
        assert!(!shows(&mut cx, sheet), "{command}: named, it goes");
        assert_eq!(title(&mut cx), "Hall", "{command}: one that will do");
        run(
            &mut cx,
            Invocation::new(command).with_args(json!({"label": ""})),
        );
    }
}
