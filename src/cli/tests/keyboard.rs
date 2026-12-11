use std::fs;

use super::*;
use crate::api;
use crate::cli::Unanswered;
use crate::cli::tests::command_line;
use crate::files::test_folder;

#[cfg(target_os = "macos")]
#[path = "keyboard+macos.rs"]
mod macos;

fn page() -> String {
    pages().unwrap().remove(0).1
}

#[test]
fn every_key_commands_start_out_with_has_its_place_and_its_row() {
    let bindings = bindings().unwrap();
    let keys: usize = reference::commands()
        .filter(|spec| spec.takes_keys())
        .map(|spec| spec.keys.len())
        .sum();
    assert_eq!(bindings.len(), keys);
    let rows = page()
        .lines()
        .filter(|line| line.starts_with("| ") && line.contains("](commands.md#"))
        .count();
    assert_eq!(rows, keys, "each listed, linked to the reference");
}

#[test]
fn a_letter_says_what_it_does_alone_and_with_shift() {
    let page = page();
    let shift_s = hotkeys::display("shift-s");
    assert!(page.contains("| S | [Next Subtitles](commands.md#next-subtitles) |"));
    assert!(page.contains(&format!(
        "| {shift_s} | [Previous Subtitles](commands.md#previous-subtitles) |"
    )));
    // S, then ⇧S, then D, as they are along the row.
    let at = |text: &str| page.find(text).unwrap();
    assert!(at("[Next Subtitles]") < at("[Previous Subtitles]"));
    assert!(at("[Previous Subtitles]") < at("[Subtitles Later]"));
}

#[test]
fn a_row_links_to_its_command_where_an_event_has_the_commands_id() {
    let page = page();
    assert!(page.contains(" | [Quit Plays](commands.md#quit-plays) |"));
    assert!(page.contains(" | [Exit Full Screen](commands.md#exit-full-screen) |"));
}

#[test]
fn a_backslash_is_escaped_in_its_row() {
    let page = page();
    assert!(page.contains("| \\\\ | [Full Screen](commands.md#full-screen) |"));
    assert_eq!(cell("a|`\\"), "a\\|\\`\\\\");
}

#[test]
fn a_key_typed_with_shift_is_on_the_key_its_typed_with() {
    let bindings = bindings().unwrap();
    let console: Vec<(&str, bool)> = bindings
        .iter()
        .filter(|binding| binding.spec.id == "block.console.toggle")
        .map(|binding| (KEYS[binding.on].name, binding.shift))
        .collect();
    assert_eq!(console, [("`", true), ("`", false)]);
}

#[test]
fn each_set_of_modifiers_has_a_drawing_the_keys_alone_first() {
    let alone = Held::new(false, false, false);
    let command = Held::new(false, false, true);
    let option_command = Held::new(false, true, true);
    let option = Held::new(false, true, false);
    let control = Held::new(true, false, false);
    let mut sorted = [control, option, option_command, command, alone];
    sorted.sort();
    assert_eq!(sorted, [alone, command, option, control, option_command]);
    assert_eq!(alone.file(), "keyboard/alone.svg");
    assert_eq!(option_command.file(), "keyboard/option-command.svg");
    assert_eq!(alone.heading(), "Alone, and with ⇧");
    assert_eq!(command.heading(), "With ⌘, and with ⇧⌘");
    assert_eq!(option_command.heading(), "With ⌥⌘, and with ⌥⇧⌘");
    assert_eq!(control.heading(), "With ⌃, and with ⌃⇧");
    let pages = pages().unwrap();
    let files: Vec<&str> = pages.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(files[..2], ["keyboard.md", "keyboard/alone.svg"]);
    for (path, text) in &pages[1..] {
        assert!(
            text.starts_with("<svg ") && text.ends_with("</svg>\n"),
            "{path}"
        );
        assert!(pages[0].1.contains(&format!("]({path})")), "{path} shown");
    }
}

#[test]
fn a_key_says_what_it_does_in_the_lines_it_has() {
    let spec = |id| api::find(id).unwrap();
    let next = spec("block.subtitles.next_track");
    let previous = spec("block.subtitles.previous_track");
    let lines = labels(&[next], &[previous], 54.0);
    assert_eq!(
        lines,
        [
            ("Next".to_owned(), false),
            ("Subtitles".to_owned(), false),
            ("⇧\u{a0}Previous".to_owned(), true),
            ("Subtitles".to_owned(), true),
        ]
    );
    // Too much for them: cut short.
    let lines = labels(&[next, previous, next], &[], 54.0);
    assert_eq!(lines.len(), LINES);
    assert!(lines[LINES - 1].0.ends_with('…'), "{lines:?}");
    // Alone, a key's lines are all for what it does so; a wide key wraps
    // less.
    assert_eq!(labels(&[], &[previous], 54.0).len(), 2);
    assert_eq!(
        labels(&[next], &[], 300.0),
        [("Next Subtitles".to_owned(), false)]
    );
}

#[test]
fn a_word_too_wide_breaks_after_a_slash() {
    assert_eq!(wrapped("Mute/Unmute", 50.0), ["Mute/", "Unmute"]);
    assert_eq!(wrapped("Mute/Unmute", 100.0), ["Mute/Unmute"]);
    assert_eq!(wrapped("Show/Hide Console", 50.0), ["Show/Hide", "Console"]);
}

#[test]
fn writes_the_page_and_its_drawings_where_its_told() {
    let folder = test_folder("keyboard");
    let ran = command_line(
        None,
        Unanswered::Fails,
        &["actions", "--keyboard", folder.to_str().unwrap()],
    );
    assert_eq!(ran.status, 0, "{ran:?}");
    for (path, text) in pages().unwrap() {
        let written = folder.join(&path);
        assert_eq!(fs::read_to_string(&written).unwrap(), text, "{path}");
        assert!(ran.out.contains(written.to_str().unwrap()), "{ran:?}");
    }
}
