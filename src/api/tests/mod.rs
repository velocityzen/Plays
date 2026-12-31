//! The registry, and commands run through `run` as the command line and
//! palette are to run them: aimed at a window or block by name, or at the
//! window in front, and turned away as they should be.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use gpui::{AnyWindowHandle, Entity, TestAppContext, VisualTestContext};
use serde_json::json;

use super::registry::{self, Scope};
use super::*;
use crate::block::Block;
use crate::palette;
use crate::player_window::PlayerWindow;
use crate::player_window::PlayerWindowHandle;
use crate::settings_window::SettingsView;
use crate::testing::{self, fixture};
use ui::theme::layout::WINDOW_SIZE;

mod scopes;
mod tells;

/// The namespaces command ids start with: what they act on, but for the
/// devices and screens Plays reaches, and the command line (ARCHITECTURE.md).
const NAMESPACES: [&str; 21] = [
    "app",
    "window",
    "block",
    "block.playback",
    "window.playback",
    "app.playback",
    "block.playlist",
    "block.audio",
    "window.audio",
    "app.audio",
    "block.subtitles",
    "window.subtitles",
    "app.subtitles",
    "block.video",
    "window.video",
    "app.video",
    "cast",
    "output",
    "screen",
    "app.settings",
    "cli",
];

#[test]
fn every_command_has_an_id_of_its_own_a_title_and_a_description() {
    let mut ids = HashSet::new();
    let mut titles = HashSet::new();
    for spec in registry::all() {
        let id = spec.id;
        assert!(ids.insert(id), "{id} twice");
        assert!(titles.insert(spec.title), "{} twice", spec.title);
        assert!(NAMESPACES.contains(&spec.namespace()), "{id}'s namespace");
        let name = &id[spec.namespace().len() + 1..];
        assert!(
            name.split('.')
                .all(|part| !part.is_empty()
                    && part.chars().all(|c| c.is_ascii_lowercase() || c == '_')),
            "{id} is lowercase words"
        );
        assert!(!spec.title.is_empty(), "{id}'s title");
        assert!(
            spec.description.ends_with('.') && spec.description.len() > 12,
            "{id} says what it does"
        );
        assert!(
            spec.keywords
                .iter()
                .all(|word| *word == word.to_lowercase()),
            "{id}'s keywords"
        );
        let names: HashSet<&str> = spec.args.iter().map(|arg| arg.name).collect();
        assert_eq!(names.len(), spec.args.len(), "{id}'s arguments");
        assert_eq!(find(id).map(|found| found.id), Some(id));
    }
    // Each command that takes keys has keys that are keys.
    for spec in registry::all().filter(|spec| spec.takes_keys()) {
        for key in spec.keys {
            assert!(
                crate::hotkeys::normalize(key).is_some(),
                "{}'s {key}",
                spec.id
            );
        }
    }
    // Run by a key, one gets no arguments, so it can't require any.
    for spec in registry::all().filter(|spec| spec.works_without_args) {
        assert!(!spec.args.is_empty(), "{} takes none anyway", spec.id);
        assert!(!spec.args.iter().any(|arg| arg.required), "{}", spec.id);
    }
    // One that takes none has none.
    for spec in registry::all().filter(|spec| !spec.takes_keys()) {
        assert!(spec.keys.is_empty(), "{} takes no keys", spec.id);
    }
    assert!(find("playback.dance").is_none());
}

#[test]
fn queries_say_what_they_hand_back_and_take_no_keys() {
    let queries: Vec<&str> = registry::all()
        .filter(|spec| spec.query)
        .map(|spec| spec.id)
        .collect();
    assert_eq!(
        queries,
        [
            "app.inspect",
            "app.formats",
            "app.equalizer.ls",
            "window.ls",
            "window.inspect",
            "block.ls",
            "block.inspect",
            "block.playlist.ls",
            "cast.ls",
            "output.ls",
            "screen.ls",
            "app.settings.ls",
            "app.settings.get",
            "app.settings.keymap",
        ]
    );
    for spec in registry::all().filter(|spec| spec.query) {
        let returns = spec.returns.unwrap_or_default();
        assert!(
            returns.ends_with('.'),
            "{} says what it hands back",
            spec.id
        );
        assert!(!spec.takes_keys(), "{} takes no keys", spec.id);
    }
    let ls = find("window.ls").unwrap();
    let described = ls.describe();
    assert_eq!(described["query"], true);
    assert_eq!(described["returns"], json!(ls.returns));
    let new = find("window.new").unwrap().describe();
    assert_eq!(new["returns"], "{window}: the new window's id.");
    assert_eq!(new["query"], false);
}

#[test]
fn describes_each_command() {
    let chapter = find("block.playback.go_to_chapter").unwrap().describe();
    assert_eq!(
        chapter,
        json!({
            "id": "block.playback.go_to_chapter",
            "title": "Go to Chapter",
            "description": "Play from the start of a chapter.",
            "keywords": ["chapters", "jump", "skip"],
            "namespace": "block.playback",
            "scope": "block",
            "keys": [],
            "args": [{
                "name": "number",
                "type": "integer",
                "min": 1,
                "required": true,
                "description": "The number of the chapter, from 1.",
            }],
            "state": true,
            "returns": null,
            "tells": ["block.playback.seeked", "block.playback.chapter_changed"],
            "query": false,
        })
    );
    let play = find("block.playback.play_pause").unwrap().describe();
    assert_eq!(play["keys"], json!(["space", "p"]));
    assert_eq!(play["state"], false);
    let all = find("app.playback.play").unwrap().describe();
    assert_eq!(all["scope"], "every_block");
    let close_all = find("block.close_all").unwrap().describe();
    assert_eq!(close_all["scope"], "blocks");
    let quit = find("app.quit").unwrap().describe();
    assert_eq!(quit["keys"], json!(["secondary-q"]));
    assert_eq!(quit["scope"], "app");
    for spec in registry::all() {
        assert_eq!(spec.describe()["id"], spec.id);
    }
}

#[test]
fn what_menus_and_controls_send_is_what_their_commands_take() {
    use super::commands::{output, playback, video, window};
    use crate::block::{cast_to, pair_and_cast, trust_and_cast};
    use crate::cast::target::{Device, Protocol, Shows};
    use crate::settings::AudioDevice;
    use media::framing::{ASPECT_RATIOS, CROPS};

    let tv = Device {
        kind: Protocol::Chromecast,
        id: "living-room".into(),
        name: "Living Room".into(),
        shows: Shows::Video,
        address: "192.0.2.7:8009".parse().unwrap(),
    };
    let headphones = AudioDevice {
        id: "00-00-5e-00-53-01".into(),
        name: "Headphones".into(),
    };
    let sent = [
        window::focus(3),
        window::show_on_screen(2),
        playback::go_to_chapter(2),
        video::set_aspect_ratio(Some(ASPECT_RATIOS[1])),
        video::set_aspect_ratio(None),
        video::set_crop(Some(CROPS[2])),
        video::set_crop(None),
        output::set_device(Some(&headphones)),
        output::set_device(None),
        output::set_block_device(Some(&headphones)),
        output::set_block_device(None),
        cast_to(Some(&tv)),
        cast_to(None),
        pair_and_cast(&tv),
        trust_and_cast(&tv),
    ];
    for Run(invocation) in sent {
        let command = &invocation.command;
        let spec = find(command).unwrap_or_else(|| panic!("no command {command}"));
        hooks::check_args(spec, &invocation.args).unwrap_or_else(|err| panic!("{command}: {err}"));
        spec.check_target(&invocation.target)
            .unwrap_or_else(|err| panic!("{command}: {err}"));
        assert_eq!(invocation.source, Source::Action, "{command}");
    }
    assert_eq!(window::focus(3).0.target.window.as_deref(), Some("#3"));
    assert_eq!(
        cast_to(Some(&tv)).0.args,
        json!({"device": "living-room", "kind": "Chromecast"})
    );
    assert_eq!(cast_to(None).0.command, "cast.stop");
    assert_eq!(pair_and_cast(&tv).0.command, "cast.pair");
    assert_eq!(pair_and_cast(&tv).0.args, cast_to(Some(&tv)).0.args);
    assert_eq!(trust_and_cast(&tv).0.command, "cast.trust");
    assert_eq!(trust_and_cast(&tv).0.args, cast_to(Some(&tv)).0.args);
    assert_eq!(
        video::set_crop(None).0.args,
        json!({"crop": null}),
        "not cropped"
    );
}

#[test]
fn an_invocation_reads_and_writes_as_json() {
    let invocation = Invocation::new("block.playback.go_to_chapter")
        .with_args(json!({"number": 2}))
        .in_window("2")
        .on_block("a1")
        .from(Source::Cli);
    let json = serde_json::to_value(&invocation).unwrap();
    assert_eq!(
        json,
        json!({
            "command": "block.playback.go_to_chapter",
            "args": {"number": 2},
            "target": {"window": "2", "block": "a1"},
            "source": "cli",
        })
    );
    assert_eq!(
        serde_json::from_value::<Invocation>(json).unwrap(),
        invocation
    );
    // Left out, there are none, and it's aimed at the window in front.
    let bare: Invocation =
        serde_json::from_value(json!({"command": "app.quit", "source": "palette"})).unwrap();
    assert_eq!(bare, Invocation::new("app.quit").from(Source::Palette));
    assert_eq!(
        serde_json::to_value(&bare).unwrap(),
        json!({"command": "app.quit", "source": "palette"})
    );
}

/// The players in `window`, in grid order.
fn players(window: PlayerWindowHandle, cx: &mut VisualTestContext) -> Vec<Entity<Block>> {
    TestAppContext::update(cx, |cx| window.read(cx).unwrap().all_blocks())
}

/// Open `files` in `window`, and wait for its blocks and what's in them to
/// be known.
fn open(
    window: PlayerWindowHandle,
    files: &[&str],
    cx: &mut VisualTestContext,
) -> Vec<Entity<Block>> {
    let paths = files.iter().map(|file| fixture(file)).collect();
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    testing::wait_until(cx, |cx| {
        TestAppContext::update(cx, |cx| {
            let players = window.read(cx).unwrap().all_blocks();
            players.len() == files.len()
                && players.iter().all(|player| {
                    let player = player.read(cx).player();
                    player.is_known() && player.subtitles_settled()
                })
        })
    });
    players(window, cx)
}

fn id(player: &Entity<Block>, cx: &mut VisualTestContext) -> String {
    TestAppContext::update(cx, |cx| player.read(cx).id().to_string())
}

/// A window number past the last that can't be taken for the end of the
/// one window's id, `id`, either: ids are hex, and a name is tried as the
/// end of one once it's no position.
fn past_the_last(id: &str) -> String {
    (2..=9)
        .map(|n| n.to_string())
        .find(|n| !id.ends_with(n.as_str()))
        .expect("an id ends with one digit")
}

/// The shortest end of `id`, from two characters to all but the first,
/// that names its block and no other: one with a hex letter in it, as
/// decimal digits alone are taken for a position, that `other`, the other
/// block's id, doesn't end with. None if it has none, as an id with no hex
/// letter past its first character hasn't.
fn end_of<'a>(id: &'a str, other: &str) -> Option<&'a str> {
    (2..id.len())
        .map(|len| &id[id.len() - len..])
        .find(|end| end.bytes().any(|byte| byte.is_ascii_alphabetic()) && !other.ends_with(end))
}

fn looping(player: &Entity<Block>, cx: &mut VisualTestContext) -> bool {
    TestAppContext::update(cx, |cx| player.read(cx).player().is_looping())
}

fn muted(player: &Entity<Block>, cx: &mut VisualTestContext) -> bool {
    TestAppContext::update(cx, |cx| player.read(cx).player().is_muted())
}

fn run_now(invocation: Invocation, cx: &mut VisualTestContext) -> Result<Value, Error> {
    let done = TestAppContext::update(cx, |cx| run(invocation, cx));
    cx.run_until_parked();
    done
}

/// Hands back where it was run from.
const SOURCE: Spec = Spec::app_with(
    "test.source",
    "Where From",
    "Say where it was run from.",
    &[],
    |args, _| Ok(json!(args.source)),
);

#[gpui::test]
fn a_command_knows_where_it_was_run_from(cx: &mut TestAppContext) {
    let (_, cx) = testing::start(cx);
    for (source, said) in [
        (Source::Action, "action"),
        (Source::Ui, "ui"),
        (Source::Palette, "palette"),
        (Source::Cli, "cli"),
        (Source::AppleScript, "applescript"),
        (Source::Shortcuts, "shortcuts"),
    ] {
        let invocation = Invocation::new("test.source").from(source);
        let ran = TestAppContext::update(&cx, |cx| run_spec(&SOURCE, invocation, cx));
        assert_eq!(ran, Ok(json!(said)));
    }
}

#[gpui::test]
fn a_command_aimed_at_a_block_acts_on_it_not_on_the_one_in_front(cx: &mut TestAppContext) {
    let (front, mut cx) = testing::start(cx);
    let [first, second] = <[_; 2]>::try_from(open(front, &["clip.mp4", "clip-ip.mkv"], &mut cx))
        .ok()
        .unwrap();
    let first_id = id(&first, &mut cx);
    let second_id = id(&second, &mut cx);
    let toggle_loop = || Invocation::new("block.playback.loop.toggle");

    // By id.
    assert_eq!(
        run_now(toggle_loop().on_block(&second_id), &mut cx),
        Ok(Value::Null)
    );
    assert!(looping(&second, &mut cx));
    assert!(!looping(&first, &mut cx), "not the one in front");
    // By position, in grid order.
    run_now(toggle_loop().on_block("2"), &mut cx).unwrap();
    assert!(!looping(&second, &mut cx));
    // By the end of its id. An id with no hex letter past its first
    // character has no end that isn't taken for a position, so this step
    // is skipped for one, naming it by its whole id again to leave it
    // looping as the steps after want.
    let end = end_of(&second_id, &first_id).unwrap_or(&second_id);
    run_now(toggle_loop().on_block(end), &mut cx).unwrap();
    assert!(looping(&second, &mut cx));
    assert!(!looping(&first, &mut cx));
    // Named by neither, the one keys go to: the first.
    run_now(toggle_loop(), &mut cx).unwrap();
    assert!(looping(&first, &mut cx));
    let loops = |target: Target, cx: &mut VisualTestContext| {
        TestAppContext::update(cx, |cx| state("block.playback.loop.toggle", &target, cx))
    };
    let block = |name: &str| Target {
        window: None,
        block: Some(name.into()),
    };
    assert_eq!(loops(block(&second_id), &mut cx), Ok(json!(true)));
    assert_eq!(loops(block("1"), &mut cx), Ok(json!(true)));
    run_now(toggle_loop().on_block("1"), &mut cx).unwrap();
    assert_eq!(loops(block("1"), &mut cx), Ok(json!(false)));

    // Another window, behind the first, as the test platform leaves it.
    let back = cx
        .update(|_, cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .unwrap();
    let [other] = <[_; 1]>::try_from(open(back, &["tone.m4a"], &mut cx))
        .ok()
        .unwrap();
    let other_id = id(&other, &mut cx);
    let in_front = |cx: &mut VisualTestContext| TestAppContext::update(cx, |cx| front_window(cx));
    assert_eq!(in_front(&mut cx), Some(front));

    // The window by its position, ⌥⌘2's, and the block keys go to in it.
    let mute = || Invocation::new("block.audio.mute.toggle");
    run_now(mute().in_window("2"), &mut cx).unwrap();
    assert!(muted(&other, &mut cx));
    assert!(!muted(&first, &mut cx), "not the window in front's");
    // A block in any window, by id.
    run_now(mute().on_block(&other_id), &mut cx).unwrap();
    assert!(!muted(&other, &mut cx));
    // A position counts in the window in front, or the one named.
    run_now(mute().on_block("1"), &mut cx).unwrap();
    assert!(muted(&first, &mut cx));
    assert!(!muted(&other, &mut cx));
    let back_id = TestAppContext::update(&cx, |cx| back.read(cx).unwrap().id().to_string());
    run_now(mute().in_window(&back_id).on_block("1"), &mut cx).unwrap();
    assert!(muted(&other, &mut cx));
    assert_eq!(
        TestAppContext::update(&cx, |cx| state(
            "block.audio.mute.toggle",
            &block(&other_id),
            cx
        )),
        Ok(json!(true))
    );
    assert_eq!(in_front(&mut cx), Some(front), "none brought to the front");

    // A window brought to the front by its position, whose blocks positions
    // count in then.
    run_now(Invocation::new("window.focus").in_window("2"), &mut cx).unwrap();
    assert_eq!(in_front(&mut cx), Some(back));
    // Settings in front, brought there again: the player window last in
    // front still is, with no stack of windows from the system to tell.
    for _ in 0..2 {
        run_now(Invocation::new("app.settings.open"), &mut cx).unwrap();
    }
    let settings = TestAppContext::update(&cx, |cx| cx.active_window());
    assert!(settings.is_some_and(|window| PlayerWindowHandle::of(window).is_none()));
    assert_eq!(in_front(&mut cx), Some(back), "behind Settings");
    run_now(mute().on_block("1"), &mut cx).unwrap();
    assert!(!muted(&other, &mut cx));
    assert!(muted(&first, &mut cx), "not the first window's");
    // As commands named nothing are.
    run_now(mute(), &mut cx).unwrap();
    assert!(muted(&other, &mut cx));
    // Every block in every window, named none.
    run_now(Invocation::new("app.playback.play"), &mut cx).unwrap();
    let playing = |player: &Entity<Block>, cx: &mut VisualTestContext| {
        TestAppContext::update(cx, |cx| player.read(cx).is_playing())
    };
    for player in [&first, &second, &other] {
        assert!(playing(player, &mut cx));
    }
    // A block closed in a window behind.
    run_now(Invocation::new("block.close").on_block(&second_id), &mut cx).unwrap();
    assert_eq!(players(front, &mut cx), [first]);
}

/// A block's command done to each block, as its twins are, reaches every
/// block in the window and none in another; its twin for every window
/// reaches them all. Aimed at a block, or a window that isn't there, it
/// changes none.
#[gpui::test]
fn a_blocks_command_done_to_each_reaches_each_block_where_it_acts(cx: &mut TestAppContext) {
    let (front, mut cx) = testing::start(cx);
    let mut blocks = open(front, &["clip.mp4", "clip-ip.mkv"], &mut cx);
    let back = cx
        .update(|_, cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .unwrap();
    blocks.extend(open(back, &["tone.m4a"], &mut cx));
    let volumes = |cx: &mut VisualTestContext| {
        (blocks.iter())
            .map(|block| TestAppContext::update(cx, |cx| block.read(cx).player().volume()))
            .collect::<Vec<_>>()
    };
    let down = || Invocation::new("window.audio.volume_down");

    let before = volumes(&mut cx);
    run_now(down(), &mut cx).unwrap();
    let after = volumes(&mut cx);
    assert!(after[0] < before[0] && after[1] < before[1], "{after:?}");
    assert_eq!(after[2], before[2], "the window behind's");

    let aimed = run_now(down().on_block("1"), &mut cx);
    assert!(matches!(aimed, Err(Error::BadArgs { .. })), "{aimed:?}");
    let gone = run_now(down().in_window("9"), &mut cx);
    assert!(gone.as_ref().is_err_and(Error::is_not_found), "{gone:?}");
    assert_eq!(volumes(&mut cx), after, "none changed");

    run_now(Invocation::new("app.audio.volume_down"), &mut cx).unwrap();
    let every = volumes(&mut cx);
    for (every, after) in every.iter().zip(&after) {
        assert!(every < after, "each turned down: {after} to {every}");
    }
}

#[gpui::test]
fn goes_to_a_chapter_by_its_number(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &["clip-chapters.mkv"], &mut cx);
    let go = |number: usize| {
        Invocation::new("block.playback.go_to_chapter").with_args(json!({"number": number}))
    };
    let at = |cx: &mut VisualTestContext| {
        TestAppContext::update(cx, |cx| {
            state("block.playback.go_to_chapter", &Target::default(), cx)
        })
    };
    assert_eq!(at(&mut cx), Ok(json!(1)), "counted from 1");
    assert_eq!(run_now(go(3), &mut cx), Ok(Value::Null), "the last");
    assert_eq!(at(&mut cx), Ok(json!(3)));
    assert_eq!(
        run_now(go(4), &mut cx),
        Err(Error::not_found("chapter", "4"))
    );
    assert_eq!(run_now(go(1), &mut cx), Ok(Value::Null));
    assert_eq!(at(&mut cx), Ok(json!(1)));
}

#[gpui::test]
fn closes_the_window_in_front_settings_too_or_the_one_named(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let back = cx
        .update(|_, cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .unwrap();
    TestAppContext::update(&cx, SettingsView::open_window);
    let settings = cx
        .windows()
        .into_iter()
        .find(|window| window.downcast::<SettingsView>().is_some())
        .unwrap();
    let mut in_settings = VisualTestContext::from_window(settings, &cx);
    in_settings.update(|window, _| window.activate_window());
    in_settings.run_until_parked();
    let open = |cx: &mut VisualTestContext| cx.windows().len();
    assert_eq!(open(&mut cx), 3);

    run_now(Invocation::new("window.close"), &mut cx).unwrap();
    assert!(
        !cx.windows().contains(&settings),
        "Settings, in front, closed"
    );
    assert_eq!(open(&mut cx), 2, "the players stay");
    run_now(Invocation::new("window.close").in_window("2"), &mut cx).unwrap();
    let ids = |cx: &mut VisualTestContext| {
        cx.windows()
            .iter()
            .map(AnyWindowHandle::window_id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&mut cx), [window.window_id()], "the second player");
    assert!(!ids(&mut cx).contains(&back.window_id()));
}

#[gpui::test]
fn each_kind_of_error_comes_back(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let bad = |message: &str| Err(Error::bad_args("block.playback.go_to_chapter", message));
    let chapter = |args: Value| Invocation::new("block.playback.go_to_chapter").with_args(args);
    let window_id = TestAppContext::update(&cx, |cx| window.read(cx).unwrap().id().to_string());

    assert_eq!(
        run_now(Invocation::new("playback.dance"), &mut cx),
        Err(Error::NoSuchCommand {
            command: "playback.dance".into()
        })
    );
    // Arguments, before anything else.
    assert_eq!(run_now(chapter(Value::Null), &mut cx), bad("needs number"));
    assert_eq!(
        run_now(chapter(json!({"number": 0})), &mut cx),
        bad("number is at least 1")
    );
    assert_eq!(
        run_now(chapter(json!({"number": 1, "at": 2})), &mut cx),
        bad("takes no at: it takes number")
    );
    assert_eq!(
        run_now(Invocation::new("app.quit").in_window("1"), &mut cx),
        Err(Error::bad_args(
            "app.quit",
            "acts on the app, not on a window or block"
        ))
    );
    assert_eq!(
        run_now(Invocation::new("block.focus.left").on_block("1"), &mut cx),
        Err(Error::bad_args(
            "block.focus.left",
            "acts on a window: name it with window, not block"
        ))
    );
    assert_eq!(
        run_now(
            Invocation::new("output.set_device").with_args(json!({"name": "Radio"})),
            &mut cx
        ),
        Err(Error::bad_args("output.set_device", "name goes with an id"))
    );

    // What it's aimed at.
    let play = || Invocation::new("block.playback.play_pause");
    assert_eq!(
        run_now(play(), &mut cx),
        Err(Error::not_found("block", format!("in window {window_id}"))),
        "an empty window"
    );
    let past = past_the_last(&window_id);
    assert_eq!(
        run_now(play().in_window(&past), &mut cx),
        Err(Error::not_found("window", past))
    );
    open(window, &["clip.mp4"], &mut cx);
    assert_eq!(run_now(play(), &mut cx), Ok(Value::Null));
    assert_eq!(
        run_now(play().on_block("zz"), &mut cx),
        Err(Error::not_found("block", "zz"))
    );
    assert_eq!(
        run_now(chapter(json!({"number": 1})), &mut cx),
        Err(Error::not_found("chapter", "1")),
        "a file without chapters"
    );
    assert_eq!(
        run_now(
            Invocation::new("output.set_device").with_args(json!({"id": "nowhere"})),
            &mut cx
        ),
        Err(Error::not_found("output", "nowhere"))
    );
    assert_eq!(
        run_now(
            Invocation::new("cast.to").with_args(json!({"device": "tv"})),
            &mut cx
        ),
        Err(Error::not_found("device", "tv"))
    );
    // Picture in Picture's isn't one where the system hasn't it.
    let pip = run_now(Invocation::new("block.picture_in_picture.toggle"), &mut cx);
    if !crate::pip::supported() {
        assert_eq!(
            pip,
            Err(Error::NoSuchCommand {
                command: "block.picture_in_picture.toggle".into()
            })
        );
    }
}

#[gpui::test]
fn open_and_open_url_open_a_window_with_none_where_others_wait_for_one(cx: &mut TestAppContext) {
    let (first, mut cx) = testing::start(cx);
    first
        .update(&mut cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    let windows = |cx: &mut VisualTestContext| TestAppContext::update(cx, |cx| target::windows(cx));
    assert_eq!(windows(&mut cx), []);
    let none = Target::default();
    let can = |command: &str, target: &Target, cx: &mut VisualTestContext| {
        TestAppContext::update(cx, |cx| can_run(command, target, cx))
    };
    let run = |command: &str, target: &Target, cx: &mut VisualTestContext| {
        let invocation = Invocation {
            target: target.clone(),
            ..Invocation::new(command)
        };
        TestAppContext::update(cx, |cx| run(invocation, cx))
    };

    // Waiting for a window: offered by none, none opened.
    for command in [
        "window.rename",
        palette::COMMAND,
        "window.full_screen.toggle",
    ] {
        assert!(!can(command, &none, &mut cx), "{command}");
        assert!(run(command, &none, &mut cx).is_err(), "{command}");
    }
    let gone = Target {
        window: Some("9".into()),
        block: None,
    };
    assert!(!can("window.open_url", &gone, &mut cx), "no window 9");
    assert!(run("window.open_url", &gone, &mut cx).is_err());
    assert_eq!(windows(&mut cx), [], "none opened for one not there");

    for command in ["window.open_files", "window.open_url"] {
        assert!(can(command, &none, &mut cx), "{command}");
    }
    run("window.open_url", &none, &mut cx).unwrap();
    let opened = windows(&mut cx);
    assert_eq!(opened.len(), 1);
    assert_eq!(
        TestAppContext::update(&cx, |cx| front_window(cx)),
        Some(opened[0]),
        "in front"
    );
    let mut opened_cx = VisualTestContext::from_window(opened[0].into(), &cx);
    assert!(
        testing::shows(&mut opened_cx, "addresses-confirm"),
        "asking for the URL there"
    );
    // One there now, it's the one asked again.
    run("window.open_files", &none, &mut cx).unwrap();
    assert_eq!(windows(&mut cx), opened);
}

#[gpui::test]
fn says_what_can_run_and_what_its_state_is(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let can = |command: &str, target: Target, cx: &mut VisualTestContext| {
        TestAppContext::update(cx, |cx| can_run(command, &target, cx))
    };
    let none = Target::default;
    let named = |window: &str| Target {
        window: Some(window.into()),
        block: None,
    };
    assert!(can("app.quit", none(), &mut cx));
    assert!(!can("app.quit", named("1"), &mut cx), "it takes none");
    assert!(!can("playback.dance", none(), &mut cx));
    assert!(can("window.full_screen.toggle", none(), &mut cx));
    assert!(can("block.close_all", named("1"), &mut cx));
    let window_id = TestAppContext::update(&cx, |cx| window.read(cx).unwrap().id().to_string());
    let past = past_the_last(&window_id);
    assert!(!can("block.close_all", named(&past), &mut cx), "no other");
    assert!(
        !can("block.playback.play_pause", none(), &mut cx),
        "no file"
    );
    assert!(
        !can("app.playback.play", none(), &mut cx),
        "no file anywhere"
    );
    assert!(can("window.close", none(), &mut cx));
    open(window, &["clip.mp4"], &mut cx);
    assert!(can("block.playback.play_pause", none(), &mut cx));
    assert!(can("app.playback.play", none(), &mut cx));
    assert!(
        !can("app.playback.play", named("1"), &mut cx),
        "it takes none"
    );
    assert_eq!(
        can("block.picture_in_picture.toggle", none(), &mut cx),
        cfg!(target_os = "macos")
    );

    let now = |command: &str, cx: &mut VisualTestContext| {
        TestAppContext::update(cx, |cx| state(command, &Target::default(), cx))
    };
    assert_eq!(
        now("block.playback.play_pause", &mut cx),
        Ok(Value::Null),
        "none to read"
    );
    assert_eq!(now("window.float_on_top.toggle", &mut cx), Ok(json!(false)));
    run_now(Invocation::new("window.float_on_top.toggle"), &mut cx).unwrap();
    assert_eq!(now("window.float_on_top.toggle", &mut cx), Ok(json!(true)));
    assert_eq!(
        now("window.float_on_top_while_playing.toggle", &mut cx),
        Ok(json!(false))
    );
    run_now(Invocation::new("window.float_on_top.toggle"), &mut cx).unwrap();

    assert_eq!(now("block.video.set_crop", &mut cx), Ok(Value::Null));
    run_now(
        Invocation::new("block.video.set_crop").with_args(json!({"crop": "16:9"})),
        &mut cx,
    )
    .unwrap();
    assert_eq!(now("block.video.set_crop", &mut cx), Ok(json!("16:9")));
    assert_eq!(
        run_now(
            Invocation::new("block.video.set_crop").with_args(json!({"crop": "5:4"})),
            &mut cx
        ),
        Err(Error::bad_args(
            "block.video.set_crop",
            "crop is one of Black Bars, 1:1, 4:3, 16:9, 1.85:1, 2.39:1"
        ))
    );
    run_now(
        Invocation::new("block.video.set_aspect_ratio").with_args(json!({"ratio": "4:3"})),
        &mut cx,
    )
    .unwrap();
    assert_eq!(
        now("block.video.set_aspect_ratio", &mut cx),
        Ok(json!("4:3"))
    );
    run_now(Invocation::new("block.video.set_aspect_ratio"), &mut cx).unwrap();
    assert_eq!(
        now("block.video.set_aspect_ratio", &mut cx),
        Ok(Value::Null)
    );

    assert_eq!(now("output.set_device", &mut cx), Ok(Value::Null));
    assert_eq!(now("output.set_block_device", &mut cx), Ok(Value::Null));
    assert_eq!(now("cast.to", &mut cx), Ok(Value::Null));
    assert_eq!(
        now("block.playback.go_to_chapter", &mut cx),
        Ok(Value::Null)
    );
    assert_eq!(now("window.full_screen.toggle", &mut cx), Ok(json!(false)));
    assert_eq!(
        TestAppContext::update(&cx, |cx| state("app.quit", &named("1"), cx)),
        Err(Error::bad_args(
            "app.quit",
            "acts on the app, not on a window or block"
        ))
    );
}

#[test]
fn scopes_are_what_their_commands_act_on() {
    let scope = |id: &str| find(id).unwrap().scope;
    assert_eq!(scope("app.quit"), Scope::App);
    assert_eq!(scope("window.close"), Scope::AnyWindow);
    assert_eq!(scope("window.focus"), Scope::Window);
    assert_eq!(scope("block.close_all"), Scope::Blocks);
    assert_eq!(scope("block.playback.play_pause"), Scope::Block);
    assert_eq!(scope("block.close"), Scope::Block);
}

/// What observes commands done hears of each that changes something,
/// run now or dispatched, as a script, the palette, a key or the menus run
/// it; not of a query, which only reads, nor of one that can't run, being
/// no command or asked wrongly.
#[gpui::test]
fn commands_done_are_told_however_they_ran_but_not_queries_nor_those_that_cant_run(
    cx: &mut TestAppContext,
) {
    let (_, mut cx) = testing::start(cx);
    let told = Rc::new(Cell::new(0));
    let heard = Rc::clone(&told);
    TestAppContext::update(&cx, |cx| {
        observe_done(cx, move |_| heard.set(heard.get() + 1)).detach()
    });
    let ran = |invocation: Invocation, cx: &mut VisualTestContext| {
        let before = told.get();
        TestAppContext::update(cx, |cx| run(invocation, cx)).ok();
        cx.run_until_parked();
        told.get() - before
    };

    assert_eq!(
        ran(Invocation::new("app.notes.toggle"), &mut cx),
        1,
        "run now"
    );
    let dispatched = told.get();
    TestAppContext::update(&cx, |cx| dispatch(Invocation::new("app.notes.toggle"), cx));
    cx.run_until_parked();
    assert_eq!(told.get() - dispatched, 1, "dispatched");

    assert_eq!(ran(Invocation::new("app.formats"), &mut cx), 0, "a query");
    assert_eq!(ran(Invocation::new("app.no_such_command"), &mut cx), 0);
    let wrongly = Invocation::new("app.notes.toggle").with_args(json!({"not": "taken"}));
    assert_eq!(ran(wrongly, &mut cx), 0, "asked wrongly");
}
