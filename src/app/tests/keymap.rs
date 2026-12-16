use gpui::{KeyContext, Keymap, Keystroke};

use super::*;
use crate::api::Run;
use crate::api::commands::{block, playback};

#[test]
fn the_number_and_tab_keys_go_from_window_to_window_wherever_they_are_pressed() {
    // With every command's keys, which none of these may be.
    let mut bindings = Hotkeys::default().bindings();
    bindings.extend(number_keys());
    let keymap = Keymap::new(bindings);
    let root = KeyContext::new_with_defaults();
    let mut player_window = KeyContext::default();
    player_window.add("PlayerWindow");
    let in_a_player = [root.clone(), player_window];
    let in_settings = [root.clone(), KeyContext::parse("Settings").unwrap()];
    let recording = [root, KeyContext::parse("Settings Recording").unwrap()];
    // An empty player window sets none.
    let empty: [KeyContext; 0] = [];
    let bound = |keys: &str, context: &[KeyContext]| {
        let keys = [Keystroke::parse(keys).unwrap()];
        let (found, _) = keymap.bindings_for_input(&keys, context);
        found.first().map(|binding| binding.action().boxed_clone())
    };

    for context in [&in_a_player[..], &in_settings[..], &empty[..]] {
        for n in 1..=9 {
            let action = bound(&format!("secondary-alt-{n}"), context).unwrap();
            assert!(action.partial_eq(&window::focus(n)), "⌥⌘{n}: {action:?}");
        }
        let next = bound("ctrl-tab", context).unwrap();
        assert!(next.partial_eq(&Run::command("window.next")));
        let back = bound("ctrl-shift-tab", context).unwrap();
        assert!(back.partial_eq(&Run::command("window.previous")));
    }
    assert!(
        bound("secondary-alt-1", &recording).is_none(),
        "Settings takes it"
    );
}

#[test]
fn in_a_player_window_the_number_keys_seek_and_with_command_go_to_its_blocks() {
    let mut bindings = Hotkeys::default().bindings();
    bindings.extend(number_keys());
    let keymap = Keymap::new(bindings);
    let root = KeyContext::new_with_defaults();
    let player_window = KeyContext::parse("PlayerWindow").unwrap();
    let in_a_player = [root.clone(), player_window.clone()];
    let typing = [
        root.clone(),
        player_window,
        KeyContext::parse("TextInput").unwrap(),
    ];
    let in_settings = [root, KeyContext::parse("Settings").unwrap()];
    // An empty player window sets none.
    let empty: [KeyContext; 0] = [];
    let bound = |keys: &str, context: &[KeyContext]| {
        let keys = [Keystroke::parse(keys).unwrap()];
        let (found, _) = keymap.bindings_for_input(&keys, context);
        found.first().map(|binding| binding.action().boxed_clone())
    };

    for n in 1..=9 {
        let seek = bound(&n.to_string(), &in_a_player).unwrap();
        assert!(
            seek.partial_eq(&playback::seek_to_percent(n * 10)),
            "{n}: {seek:?}"
        );
        assert!(bound(&n.to_string(), &typing).is_none(), "{n} is typed");
        for context in [&in_a_player[..], &typing[..]] {
            let focus = bound(&format!("secondary-{n}"), context).unwrap();
            assert!(focus.partial_eq(&block::focus_number(n)), "⌘{n}: {focus:?}");
        }
        for context in [&in_settings[..], &empty[..]] {
            assert!(bound(&n.to_string(), context).is_none(), "{n}");
            assert!(
                bound(&format!("secondary-{n}"), context).is_none(),
                "⌘{n}: no blocks there"
            );
        }
    }
    assert!(bound("0", &in_a_player).is_none(), "0 isn't one");
    assert!(bound("shift-5", &in_a_player).is_none());
}
