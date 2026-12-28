use std::collections::HashSet;

use gpui::{KeyContext, Keymap, Keystroke};
use serde_json::{Value, json};

use super::*;

/// The command `key` runs, pressed in `contexts`.
fn bound(keymap: &Keymap, key: &str, contexts: &[KeyContext]) -> Option<String> {
    let keys = [Keystroke::parse(key).unwrap()];
    let (found, _) = keymap.bindings_for_input(&keys, contexts);
    found.first().map(|binding| {
        let run = binding.action().as_any().downcast_ref::<Run>();
        run.expect("keys run commands").0.command.clone()
    })
}

/// The first command `key` is for, if any.
fn command_for(hotkeys: &Hotkeys, key: &str) -> Option<&'static str> {
    hotkeys
        .0
        .iter()
        .find(|(_, keys)| keys.iter().any(|k| k == key))
        .map(|(command, _)| *command)
}

fn context(names: &str) -> KeyContext {
    KeyContext::parse(names).unwrap()
}

/// The keys two commands have where both work, each once.
pub(super) fn twice(hotkeys: &Hotkeys) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut twice: Vec<String> = Vec::new();
    for spec in commands() {
        let mut keys = hotkeys.keys(spec.id).to_vec();
        keys.dedup();
        for key in keys {
            if !seen.insert((key.clone(), in_players(spec.reach))) && !twice.contains(&key) {
                twice.push(key);
            }
        }
    }
    twice
}

/// The keys a settings file's `hotkeys` give each command.
pub(super) fn read(file: Value) -> Hotkeys {
    let hotkeys = serde_json::from_value(file).unwrap();
    let settings = Settings {
        hotkeys,
        ..Settings::default()
    };
    Hotkeys::clone(&Hotkeys::of(&settings))
}

#[test]
fn every_command_that_takes_keys_has_its_own_and_they_dont_clash() {
    let hotkeys = Hotkeys::default();
    for spec in api::all() {
        assert_eq!(
            hotkeys.0.contains_key(spec.id),
            spec.takes_keys(),
            "{}",
            spec.id
        );
    }
    // The app's, a window's, and those keys never ran before.
    assert_eq!(
        hotkeys.keys("app.settings.open"),
        [normalize("secondary-,").unwrap()]
    );
    assert_eq!(
        hotkeys.keys("window.open_files"),
        [normalize("secondary-o").unwrap()]
    );
    assert_eq!(hotkeys.keys("app.playback.play"), [] as [String; 0]);
    assert!(hotkeys.0.contains_key("app.playback.play"));
    // Needing what they act on named, or arguments, they take none.
    assert!(!hotkeys.0.contains_key("window.focus"));
    assert!(!hotkeys.0.contains_key("window.show_on_display"));
    assert!(!hotkeys.0.contains_key("block.video.set_crop"));
    // Unless they do what they say without them, as their twins do.
    assert_eq!(hotkeys.keys("block.playback.ab_loop.set_a"), [";"]);
    assert_eq!(hotkeys.keys("block.playback.ab_loop.set_b"), ["'"]);
    assert!(hotkeys.0.contains_key("app.playback.ab_loop.set_a"));

    let mut seen = HashSet::new();
    for spec in commands() {
        assert_eq!(
            hotkeys.keys(spec.id).len(),
            spec.keys.len(),
            "{} has a key that isn't one",
            spec.id
        );
        for key in hotkeys.keys(spec.id) {
            assert!(
                seen.insert((key.clone(), in_players(spec.reach))),
                "{key} is used twice"
            );
        }
    }
    assert_eq!(hotkeys.keys("block.playback.play_pause"), ["space", "p"]);
    assert_eq!(command_for(&hotkeys, "="), Some("block.subtitles.bigger"));
    assert_eq!(
        command_for(&hotkeys, "\\"),
        Some("window.full_screen.toggle")
    );
    assert_eq!(command_for(&hotkeys, "r"), Some("block.subtitles.up"));
    assert_eq!(command_for(&hotkeys, "f"), Some("block.subtitles.down"));
    // Each choice a letter on, Shift and it back.
    for (letter, next, previous) in [
        (
            "s",
            "block.subtitles.next_track",
            "block.subtitles.previous_track",
        ),
        ("w", "block.audio.next_track", "block.audio.previous_track"),
        ("v", "block.video.next_track", "block.video.previous_track"),
        (
            "x",
            "block.video.next_aspect_ratio",
            "block.video.previous_aspect_ratio",
        ),
        ("c", "block.video.next_crop", "block.video.previous_crop"),
        (
            "b",
            "block.video.next_tone_mapping",
            "block.video.previous_tone_mapping",
        ),
    ] {
        assert_eq!(command_for(&hotkeys, letter), Some(next));
        assert_eq!(
            command_for(&hotkeys, &format!("shift-{letter}")),
            Some(previous)
        );
    }
}

#[test]
fn a_key_runs_what_its_place_is_for_not_what_it_types() {
    let keymap = Keymap::new(Hotkeys::default().bindings());
    let player = [KeyContext::new_with_defaults(), context("PlayerWindow")];
    let run = |key: &str| bound(&keymap, key, &player);
    // With the Russian layout on, the US ` and ~ type ] and [, which are
    // Faster and Slower's.
    assert_eq!(run("`->]").as_deref(), Some("block.console.toggle"));
    assert_eq!(run("~->[").as_deref(), Some("block.console.toggle"));
    // Its S types ы, and its / a full stop, Next Frame's.
    assert_eq!(run("s->ы").as_deref(), Some("block.subtitles.next_track"));
    assert_eq!(run("/->."), None);
}

#[test]
fn binds_each_key_where_its_command_works() {
    let keymap = Keymap::new(Hotkeys::default().bindings());
    let root = KeyContext::new_with_defaults();
    let player = [root.clone(), context("PlayerWindow")];
    let typing = [root.clone(), context("PlayerWindow"), context("TextInput")];
    let elsewhere = [root.clone(), context("Settings")];
    let recording = [root.clone(), context("Settings Recording")];
    // The palette over a player window, waiting for keys.
    let palette_recording = [
        root,
        context("PlayerWindow"),
        context("CommandPalette Recording"),
    ];
    // An empty player window sets no context.
    let empty: [KeyContext; 0] = [];
    let run = |key: &str, contexts: &[KeyContext]| bound(&keymap, key, contexts);

    // A player window's keys: there, but not while typing, nor elsewhere.
    assert_eq!(
        run("space", &player).as_deref(),
        Some("block.playback.play_pause")
    );
    assert_eq!(run("space", &typing), None);
    assert_eq!(run("space", &elsewhere), None);
    assert_eq!(
        run("l", &player).as_deref(),
        Some("block.playback.loop.toggle")
    );
    assert_eq!(run("l", &typing), None);
    assert_eq!(run("space", &empty), None);
    // ⌘W: the file in front in a player window with files; else, typing
    // in one too, the window in front.
    assert_eq!(run("secondary-w", &player).as_deref(), Some("block.close"));
    assert_eq!(run("secondary-w", &typing).as_deref(), Some("window.close"));
    assert_eq!(
        run("secondary-w", &elsewhere).as_deref(),
        Some("window.close")
    );
    assert_eq!(run("secondary-w", &empty).as_deref(), Some("window.close"));
    assert_eq!(
        run("secondary-shift-w", &typing).as_deref(),
        Some("block.close_all")
    );
    assert_eq!(run("secondary-shift-w", &elsewhere), None);
    // ⌘O anywhere, typing too, but not while Settings records a key.
    for contexts in [&player[..], &typing, &elsewhere, &empty] {
        assert_eq!(
            run("secondary-o", contexts).as_deref(),
            Some("window.open_files")
        );
        assert_eq!(run("ctrl-tab", contexts).as_deref(), Some("window.next"));
    }
    assert_eq!(run("secondary-o", &recording), None);
    // None of them while the palette records a key over a player window.
    for key in ["space", "l", "secondary-w", "secondary-o"] {
        assert_eq!(run(key, &palette_recording), None, "{key}");
    }

    // With the window's Close given other keys, ⌘W closes the file in
    // front while typing too.
    let mut hotkeys = Hotkeys::default();
    hotkeys.remove("window.close", &normalize("secondary-w").unwrap());
    let keymap = Keymap::new(hotkeys.bindings());
    assert_eq!(
        bound(&keymap, "secondary-w", &typing).as_deref(),
        Some("block.close")
    );

    // A key that types, given a command that works anywhere or on the
    // file in front, leaves typing alone, and Settings, whose controls
    // take the keys.
    let mut hotkeys = Hotkeys::default();
    hotkeys.add("app.settings.open", "k");
    hotkeys.add("block.close", "x");
    let keymap = Keymap::new(hotkeys.bindings());
    assert_eq!(bound(&keymap, "x", &player).as_deref(), Some("block.close"));
    assert_eq!(bound(&keymap, "x", &typing), None);
    assert_eq!(bound(&keymap, "k", &elsewhere), None);
    assert_eq!(
        bound(&keymap, "k", &empty).as_deref(),
        Some("app.settings.open")
    );
    assert_eq!(bound(&keymap, "k", &typing), None);
    assert_eq!(bound(&keymap, "k", &recording), None);
}

#[test]
fn moves_a_key_to_its_new_command() {
    let mut hotkeys = Hotkeys::default();
    assert_eq!(
        hotkeys.add("block.playback.restart", "p"),
        Some("block.playback.play_pause")
    );
    assert_eq!(hotkeys.keys("block.playback.play_pause"), ["space"]);
    assert_eq!(hotkeys.keys("block.playback.restart"), ["home", "p"]);
    assert_eq!(hotkeys.add("block.playback.restart", "home"), None);
    assert_eq!(hotkeys.keys("block.playback.restart"), ["p", "home"]);
    hotkeys.remove("block.playback.restart", "p");
    assert_eq!(hotkeys.keys("block.playback.restart"), ["home"]);
    assert_eq!(hotkeys.add("block.playback.restart", "not a key"), None);
    assert_eq!(hotkeys.keys("block.playback.restart"), ["home"]);

    // One that takes no keys gets none.
    assert_eq!(hotkeys.add("window.focus", "g"), None);
    assert_eq!(command_for(&hotkeys, "g"), None);
}

#[test]
fn a_key_moves_only_among_commands_that_work_where_it_does() {
    let mut hotkeys = Hotkeys::default();
    let w = normalize("secondary-w").unwrap();
    // Given back to the file in front, the window in front keeps it.
    hotkeys.remove("block.close", &w);
    assert_eq!(hotkeys.add("block.close", &w), None);
    assert_eq!(hotkeys.keys("window.close").last(), Some(&w));
    // Given to another in a player window, the file in front's goes.
    assert_eq!(
        hotkeys.add("block.playback.restart", &w),
        Some("block.close")
    );
    assert!(!hotkeys.keys("block.close").contains(&w));
    assert!(hotkeys.keys("window.close").contains(&w));
    // And to another that works anywhere, the window in front's.
    assert_eq!(hotkeys.add("app.about", &w), Some("window.close"));
    assert!(!hotkeys.keys("window.close").contains(&w));
    assert_eq!(hotkeys.keys("app.about"), std::slice::from_ref(&w));
    assert_eq!(hotkeys.keys("block.playback.restart").last(), Some(&w));
}

#[test]
fn reads_and_writes_the_settings_file() {
    let mut hotkeys = Hotkeys::default();
    hotkeys.add("block.audio.mute.toggle", "shift-y");
    hotkeys.remove("block.playback.play_pause", "p");
    hotkeys.add("window.open_files", "secondary-shift-k");
    let saved = serde_json::to_value(hotkeys.changed()).unwrap();
    // Under their commands' ids.
    let names: Vec<&str> = saved
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        names,
        [
            "block.audio.mute.toggle",
            "block.playback.play_pause",
            "window.open_files"
        ]
    );
    assert_eq!(saved["block.playback.play_pause"], json!(["space"]));
    assert_eq!(read(saved), hotkeys);

    // Missing commands keep their defaults; unknown ones, names that
    // aren't ids, and bad keys go.
    let read = read(json!({
        "block.playback.play_pause": ["k", "bad key"],
        "dance": ["d"],
        "loop": ["alt-l"],
        "block.playback.restart": ["shift-k"],
    }));
    assert_eq!(read.keys("block.playback.play_pause"), ["k"]);
    assert_eq!(
        read.keys("block.playback.loop.toggle"),
        Hotkeys::default().keys("block.playback.loop.toggle")
    );
    assert_eq!(read.keys("block.playback.restart"), ["shift-k"]);
    assert_eq!(
        read.keys("block.audio.mute.toggle"),
        Hotkeys::default().keys("block.audio.mute.toggle")
    );
    assert_eq!(read.0.len(), commands().count());
}

#[test]
fn a_key_saved_for_one_command_runs_it_alone_where_both_work() {
    assert_eq!(twice(&Hotkeys::default()), [] as [String; 0]);
    // A key saved for one that another starts out with: the one it was
    // saved for has it.
    let saved = read(json!({"block.subtitles.up": ["p"]}));
    assert_eq!(saved.keys("block.subtitles.up"), ["p"]);
    assert_eq!(saved.keys("block.playback.play_pause"), ["space"]);
    assert_eq!(twice(&saved), [] as [String; 0]);
    // Given to two, or twice to one: one has it, once.
    let both = read(json!({
        "block.subtitles.up": ["k", "k"],
        "block.subtitles.down": ["k"],
    }));
    let k = |command| both.keys(command).iter().filter(|key| *key == "k").count();
    assert_eq!(k("block.subtitles.up") + k("block.subtitles.down"), 1);
    assert_eq!(twice(&both), [] as [String; 0]);
    // A block's in front of the app's where both work: each keeps it.
    let apart = read(json!({
        "app.settings.open": ["secondary-k"],
        "block.playback.restart": ["secondary-k"],
    }));
    assert_eq!(
        apart.keys("app.settings.open"),
        [normalize("secondary-k").unwrap()]
    );
    assert_eq!(
        apart.keys("block.playback.restart"),
        apart.keys("app.settings.open")
    );
}

#[test]
fn saves_only_changed_keys_so_new_defaults_arrive() {
    assert_eq!(
        serde_json::to_string(&Hotkeys::default().changed()).unwrap(),
        "{}"
    );
    let mut hotkeys = Hotkeys::default();
    hotkeys.remove("block.playback.restart", "home");
    assert_eq!(
        serde_json::to_string(&hotkeys.changed()).unwrap(),
        r#"{"block.playback.restart":[]}"#
    );
    // A file's keys are read as it saved them, keys a command started out
    // with before too; those it doesn't mention are today's.
    let read = read(json!({
        "block.playback.next_frame": ["alt-right", "."],
        "block.video.take_screenshot": ["s"],
    }));
    assert_eq!(read.keys("block.playback.next_frame"), ["alt-right", "."]);
    assert_eq!(read.keys("block.video.take_screenshot"), ["s"]);
    let today = Hotkeys::default();
    assert_eq!(
        read.keys("block.playback.previous_frame"),
        today.keys("block.playback.previous_frame")
    );
}

#[test]
fn settings_read_keep_only_keys_that_commands_have() {
    let file = r#"{"max_volume": 0.5, "hotkeys": {
        "block.playback.play_pause": ["space", "p"],
        "block.playback.restart": ["shift-K", "bad key"],
        "dance": ["d"]
    }}"#;
    let settings = settled(Settings::import(file).unwrap());
    let kept: Vec<_> = settings.hotkeys.0.iter().collect();
    assert_eq!(
        kept,
        [(
            &"block.playback.restart".to_owned(),
            &vec!["shift-k".to_owned()]
        )]
    );
    assert_eq!(settings.max_volume, 0.5, "the rest left be");
    assert_eq!(settled(settings.clone()), settings, "settled once");
}

#[test]
fn keys_worked_out_follow_the_settings_asked_about() {
    let mut settings = Settings::default();
    let before = Hotkeys::of(&settings);
    assert!(
        Rc::ptr_eq(&before, &Hotkeys::of(&settings.clone())),
        "the same keys, worked out once"
    );
    change(&mut settings, |hotkeys| {
        hotkeys.add("block.playback.restart", "p");
    });
    let keys = |settings: &Settings, command| Hotkeys::of(settings).keys(command).to_vec();
    assert_eq!(keys(&settings, "block.playback.play_pause"), ["space"]);
    assert_eq!(keys(&settings, "block.playback.restart"), ["home", "p"]);
    assert_eq!(*Hotkeys::of(&Settings::default()), *before);
}

#[test]
fn shows_keys() {
    if cfg!(target_os = "macos") {
        assert_eq!(display("ctrl-cmd-f"), "⌃⌘F");
        assert_eq!(display("cmd-shift-l"), "⇧⌘L");
        assert_eq!(display("alt-right"), "⌥→");
        assert_eq!(display("escape"), "⎋");
    } else {
        assert_eq!(display("ctrl-alt-f"), "Ctrl+Alt+F");
        assert_eq!(display("shift-home"), "Shift+Home");
    }
    assert_eq!(display("space"), "Space");
    assert_eq!(display("f11"), "F11");
    assert_eq!(display("."), ".");
}

#[test]
fn a_blocks_keys_work_in_its_playlist_window_but_while_typing_there() {
    let keymap = Keymap::new(Hotkeys::default().bindings());
    let root = KeyContext::new_with_defaults();
    let list = [
        root.clone(),
        context("PlaylistWindow"),
        context("PlaylistRows"),
    ];
    let typing = [
        root,
        context("PlaylistWindow"),
        context("AddUrls"),
        context("TextInput"),
    ];
    let run = |key: &str, contexts: &[KeyContext]| bound(&keymap, key, contexts);
    assert_eq!(
        run("space", &list).as_deref(),
        Some("block.playback.play_pause")
    );
    assert_eq!(
        run("shift-p", &list).as_deref(),
        Some("block.playlist.window.toggle")
    );
    assert_eq!(
        run("secondary-right", &list).as_deref(),
        Some("block.playback.next_file")
    );
    assert_eq!(run("space", &typing), None);
    assert_eq!(run("m", &typing), None);
    // ⌘W closes it, not the file; a window's keys and every block's don't
    // work there.
    assert_eq!(run("secondary-w", &list).as_deref(), Some("window.close"));
    assert_eq!(run("h", &list), None);
    assert_eq!(run("shift-space", &list), None);
}

/// In the equalizer window, those of its block's keys work that don't type,
/// but in the sheet asking for a name.
#[test]
fn a_blocks_keys_that_dont_type_work_in_its_equalizer_window() {
    let keymap = Keymap::new(Hotkeys::default().bindings());
    let root = KeyContext::new_with_defaults();
    let window = context("EqualizerWindow");
    let naming = [root.clone(), window.clone(), context("TextInput")];
    let faders = [root, window];
    let toggle = "block.audio.equalizer.toggle";
    for (key, command) in [
        ("secondary-e", "block.audio.equalizer.window.toggle"),
        ("secondary-alt-e", toggle),
        ("secondary-right", "block.playback.next_file"),
    ] {
        assert_eq!(bound(&keymap, key, &faders).as_deref(), Some(command));
        assert_eq!(bound(&keymap, key, &naming), None, "{key}");
    }
    for key in ["space", "m", "up"] {
        assert_eq!(bound(&keymap, key, &faders), None, "{key} is the controls'");
    }
    let close = bound(&keymap, "secondary-w", &faders);
    assert_eq!(close.as_deref(), Some("window.close"), "not the file");
}

/// Where Tab, the arrows and Space are for the controls, no command has a key
/// that types, though ⌘W closes the window.
#[test]
fn keys_that_type_are_for_the_controls_of_a_window_that_has_them() {
    let keymap = Keymap::new(read(json!({"window.next": ["up"]})).bindings());
    let run = |key: &str, place: &str| {
        let contexts = [KeyContext::new_with_defaults(), context(place)];
        bound(&keymap, key, &contexts)
    };
    assert_eq!(run("up", "About").as_deref(), Some("window.next"));
    for place in ["Settings", "EqualizerWindow"] {
        assert_eq!(run("up", place), None, "{place}");
        let close = run("secondary-w", place);
        assert_eq!(close.as_deref(), Some("window.close"), "{place}");
    }
}
