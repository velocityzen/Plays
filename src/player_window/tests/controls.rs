//! What a window's controls send: each runs its command through the API,
//! aimed at its own block or window. `api::hooks::intercept` notes what's sent
//! without running it, so one block can have every control clicked; what
//! the commands do is tested with them.

use gpui::{TestAppContext, VisualTestContext, point, px};
use serde_json::{Value, json};

use super::open;
use crate::api::{self, Invocation};
use crate::pip;
use crate::player_window::PlayerWindowHandle;
use crate::testing::{
    self, A_MOMENT, SLOWLY, click, double_click, drag, drag_from, find, hover, press, shows,
    wait_until,
};

/// A stream's URL, at an address kept for examples, with the user and
/// password it's watched with, which the URL sent keeps.
const URL: &str = "rtsp://viewer:secret@192.0.2.1/live";

/// Another stream, opened with the first.
const SECOND_URL: &str = "https://192.0.2.2/live/stream.m3u8";

/// The API's name for block `at` in `window`.
fn block_name(window: PlayerWindowHandle, at: usize, cx: &VisualTestContext) -> String {
    window
        .read_with(cx, |player_window, cx| {
            player_window.blocks()[at].read(cx).id().to_string()
        })
        .unwrap()
}

/// The API's name for `window`.
fn window_name(window: PlayerWindowHandle, cx: &VisualTestContext) -> String {
    window
        .read_with(cx, |player_window, _| player_window.id().to_string())
        .unwrap()
}

/// What was sent since last asked, once it's been sent.
fn sent(cx: &mut VisualTestContext) -> Vec<Invocation> {
    cx.run_until_parked();
    cx.update(|_, cx| api::hooks::recorded(cx))
}

/// The one invocation sent since last asked.
fn sent_one(cx: &mut VisualTestContext, control: &str) -> Invocation {
    let mut sent = sent(cx);
    assert_eq!(sent.len(), 1, "{control} sends one command: {sent:?}");
    sent.remove(0)
}

/// A number in `args`.
fn number(args: &Value, name: &str) -> f64 {
    args[name]
        .as_f64()
        .unwrap_or_else(|| panic!("{name} in {args}"))
}

#[gpui::test]
fn each_of_a_blocks_controls_sends_its_command_to_it(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip-subs.mkv"], false);
    let view = window
        .read_with(&cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap();
    wait_until(&mut cx, |cx| {
        view.read_with(cx, |view, _| view.knows_neighbors())
    });
    let duration = view
        .read_with(&cx, |view, _| view.duration())
        .expect("its length");
    let block = block_name(window, 0, &cx);
    let on_block = |command: &str, args: Value| {
        Invocation::new(command)
            .with_args(args)
            .on_block(block.clone())
    };
    cx.update(|_, cx| api::hooks::intercept(cx));
    hover(&mut cx, "block-0");

    for (control, command) in [
        ("play", "block.playback.play_pause"),
        ("skip-back", "block.playback.seek_backward"),
        ("skip-forward", "block.playback.seek_forward"),
        ("previous", "block.playback.previous_file"),
        ("next", "block.playback.next_file"),
        ("loop", "block.playback.loop.toggle"),
        ("mute", "block.audio.mute.toggle"),
        ("maximize", "block.zoom"),
        ("close", "block.close"),
    ] {
        click(&mut cx, control);
        assert_eq!(sent(&mut cx), [on_block(command, Value::Null)], "{control}");
    }
    if pip::supported() {
        // Once it shows a picture, drawn.
        testing::wait_in_window(&mut cx, |cx| shows(cx, "pip"));
        click(&mut cx, "pip");
        assert_eq!(
            sent(&mut cx),
            [on_block("block.picture_in_picture.toggle", Value::Null)]
        );
    }
    double_click(&mut cx, "block-0");
    assert_eq!(
        sent(&mut cx),
        [on_block("block.zoom", Value::Null)],
        "a double click"
    );

    // Pressed and let go in the middle: half way, once let go.
    click(&mut cx, "seek");
    let seek = sent_one(&mut cx, "the seek bar");
    assert_eq!(seek.command, "block.playback.seek");
    assert_eq!(seek.target.block.as_deref(), Some(block.as_str()));
    let time = number(&seek.args, "time");
    assert!((time / duration - 0.5).abs() < 0.2, "{time} of {duration}");

    click(&mut cx, "volume");
    let volume = sent_one(&mut cx, "the volume slider");
    assert_eq!(volume.command, "block.audio.set_volume");
    assert_eq!(volume.target.block.as_deref(), Some(block.as_str()));
    let volume = number(&volume.args, "volume");
    assert!((volume - 50.0).abs() < 20.0, "{volume}");

    // Its one audio track, its subtitles, and none: rows by stream.
    for (row, command, number) in [
        ("track-2", "block.audio.select_track", json!(1)),
        ("track-3", "block.subtitles.select_track", json!(1)),
        ("track-0", "block.subtitles.select_track", Value::Null),
    ] {
        click(&mut cx, "tracks");
        click(&mut cx, row);
        assert_eq!(
            sent(&mut cx),
            [on_block(command, json!({"number": number}))],
            "{row}"
        );
        assert!(!shows(&mut cx, row), "the menu closes");
    }
}

#[gpui::test]
fn a_block_popped_out_or_dropped_on_another_and_the_url_dialog_send_theirs(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-ip.mkv"], false);
    let (first, second) = (block_name(window, 0, &cx), block_name(window, 1, &cx));
    cx.update(|_, cx| api::hooks::intercept(cx));

    hover(&mut cx, "block-1");
    click(&mut cx, "pop-out");
    assert_eq!(
        sent(&mut cx),
        [Invocation::new("block.move_to_new_window").on_block(second.clone())]
    );

    drag(&mut cx, "block-0", "block-1");
    assert_eq!(
        sent(&mut cx),
        [Invocation::new("block.swap")
            .with_args(json!({"with": second}))
            .on_block(first.clone())],
        "onto the middle of the block it's dropped on"
    );
    let onto = find(&mut cx, "block-1");
    let from = find(&mut cx, "block-0").center();
    let near_right = point(onto.right() - px(4.), onto.center().y);
    drag_from(&mut cx, from, near_right - from);
    assert_eq!(
        sent(&mut cx),
        [Invocation::new("block.place")
            .with_args(json!({"beside": second, "side": "right"}))
            .on_block(first)],
        "near its edge, on that side"
    );

    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.show_open_url(cx)
        })
        .unwrap();
    assert!(
        shows(&mut cx, "addresses-sheet"),
        "in a sheet over the blocks"
    );
    assert!(
        !testing::takes_keys(window, &mut cx),
        "the sheet takes the keys"
    );
    cx.simulate_input(URL);
    press(&mut cx, "enter");
    assert_eq!(
        sent(&mut cx),
        [Invocation::new("app.open")
            .with_args(json!({"urls": [URL]}))
            .in_window(window_name(window, &cx))]
    );
    assert!(
        !shows(&mut cx, "addresses-sheet"),
        "the sheet goes once it opens it"
    );
    assert!(
        testing::takes_keys(window, &mut cx),
        "the window takes them back"
    );

    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.show_open_url(cx)
        })
        .unwrap();
    cx.simulate_input(&format!("{SECOND_URL} {URL}"));
    press(&mut cx, "enter");
    assert_eq!(
        sent(&mut cx),
        [Invocation::new("app.open")
            .with_args(json!({"urls": [SECOND_URL, URL]}))
            .in_window(window_name(window, &cx))],
        "several at once, in order"
    );
}

#[gpui::test]
fn an_empty_windows_buttons_and_open_url_send_theirs_to_it(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let name = window_name(window, &cx);
    let in_window = |command: &str, args: Value| {
        Invocation::new(command)
            .with_args(args)
            .in_window(name.clone())
    };
    cx.update(|_, cx| api::hooks::intercept(cx));

    click(&mut cx, "open-empty");
    assert_eq!(sent(&mut cx), [in_window("window.open_files", Value::Null)]);
    click(&mut cx, "open-url-empty");
    assert_eq!(sent(&mut cx), [in_window("window.open_url", Value::Null)]);

    // What's typed in its dialog opens in the window.
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.show_open_url(cx)
        })
        .unwrap();
    cx.simulate_input(URL);
    press(&mut cx, "enter");
    assert_eq!(
        sent(&mut cx),
        [in_window("app.open", json!({"urls": [URL]}))]
    );

    // Several, a space apart, open at once.
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.show_open_url(cx)
        })
        .unwrap();
    cx.simulate_input(&format!("{URL} {SECOND_URL}"));
    press(&mut cx, "enter");
    assert_eq!(
        sent(&mut cx),
        [in_window("app.open", json!({"urls": [URL, SECOND_URL]}))]
    );
}

/// Over an empty window, Open URL is the dialog a playing one shows, what's
/// under it as it was. Cancelled, what was typed is gone; a file opened
/// another way leaves it up, with what's typed and the keys.
#[gpui::test]
fn open_url_is_a_dialog_over_an_empty_window_too(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let (start, rest) = URL.split_at(8);
    let under = ["logo", "open-empty", "open-url-empty"];
    let before = under.map(|part| find(&mut cx, part));
    click(&mut cx, "open-url-empty");
    assert!(shows(&mut cx, "addresses-sheet"));
    assert_eq!(under.map(|part| find(&mut cx, part)), before);

    cx.simulate_input("typed");
    press(&mut cx, "escape");
    assert!(!shows(&mut cx, "addresses-sheet"));
    assert!(testing::takes_keys(window, &mut cx));

    click(&mut cx, "open-url-empty");
    cx.simulate_input(start);
    open(window, &mut cx, &["clip.mp4"], false);
    assert!(shows(&mut cx, "addresses-sheet"), "it stays up");
    cx.simulate_input(rest);
    cx.update(|_, cx| api::hooks::intercept(cx));
    press(&mut cx, "enter");
    assert_eq!(
        sent(&mut cx),
        [Invocation::new("app.open")
            .with_args(json!({"urls": [URL]}))
            .in_window(window_name(window, &cx))]
    );
    assert!(!shows(&mut cx, "addresses-sheet"));
    assert!(testing::takes_keys(window, &mut cx));
}

/// Cancelled, Open URL fades out over a window that has the keys back, and
/// asked for meanwhile it comes anew, without what was typed.
#[gpui::test]
fn open_url_can_be_asked_for_again_as_it_fades_out(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let ask = |cx: &mut VisualTestContext| {
        window
            .update(cx, |player_window, _, cx| player_window.show_open_url(cx))
            .unwrap();
    };
    ask(&mut cx);
    cx.simulate_input("typed");
    testing::fade_over(&mut cx, SLOWLY);
    press(&mut cx, "escape");
    cx.executor().advance_clock(A_MOMENT);
    assert!(shows(&mut cx, "addresses-sheet"), "on its way out");
    assert!(
        testing::takes_keys(window, &mut cx),
        "the window has them back already"
    );
    click(&mut cx, "text-input");
    assert!(
        testing::takes_keys(window, &mut cx),
        "its field takes none now"
    );

    ask(&mut cx);
    assert!(!testing::takes_keys(window, &mut cx), "up again");
    cx.simulate_input(URL);
    cx.update(|_, cx| api::hooks::intercept(cx));
    press(&mut cx, "enter");
    assert_eq!(
        sent(&mut cx),
        [Invocation::new("app.open")
            .with_args(json!({"urls": [URL]}))
            .in_window(window_name(window, &cx))]
    );

    cx.executor().advance_clock(SLOWLY);
    assert!(!shows(&mut cx, "addresses-sheet"), "gone once out");
}
