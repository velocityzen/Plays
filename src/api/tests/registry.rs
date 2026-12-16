use std::fs;
use std::path::{Path, PathBuf};

use super::*;
use crate::api::events::kinds;

/// Every command written, whether this system has what it does or not.
fn written() -> impl Iterator<Item = &'static Spec> {
    commands::ALL.iter().flat_map(|commands| commands.iter())
}

#[test]
fn a_command_this_system_cant_run_isnt_there() {
    for spec in written() {
        assert_eq!(find(spec.id).is_some(), (spec.available)(), "{}", spec.id);
    }
    // Picture in Picture's where it has it, on macOS 26 and later.
    for id in [
        "block.picture_in_picture.toggle",
        "block.picture_in_picture.on",
        "block.picture_in_picture.off",
    ] {
        assert_eq!(find(id).is_some(), crate::pip::supported(), "{id}");
    }
    assert_eq!(find("cli.install").is_some(), cfg!(target_os = "macos"));
}

#[test]
fn every_command_written_and_each_twin_is_defined_on_any_system_and_no_other() {
    for spec in written().chain(all()) {
        assert_eq!(defined(spec.id).map(|spec| spec.id), Some(spec.id));
    }
    for id in [
        "block.picture_in_picture.toggle",
        "cli.install",
        "app.playback.play_pause",
    ] {
        assert!(defined(id).is_some(), "{id}");
    }
    for id in ["block.playback.play_pausee", "app.close_all", "block", ""] {
        assert!(defined(id).is_none(), "{id}");
    }
}

#[test]
fn a_windows_command_for_its_blocks_has_its_twin_for_every_window() {
    let window = find("window.playback.play_pause").unwrap();
    let twin = find("app.playback.play_pause").unwrap();
    assert_eq!(twin.title, "Play/Pause in Every Window");
    assert_eq!(
        twin.description,
        "If any of the files in every window plays, pause them all. If not, play them all."
    );
    assert_eq!(twin.scope, Scope::EveryBlock);
    assert_eq!(twin.namespace(), "app.playback");
    assert!(window.keys.is_empty());
    assert_eq!(twin.keys, ["shift-space"]);
    assert_eq!((twin.tells, twin.keywords), (window.tells, window.keywords));
    // A window's own keys are its alone.
    assert_eq!(find("window.fit.toggle").unwrap().keys, ["ctrl-|"]);
    assert!(find("app.fit.toggle").unwrap().keys.is_empty());
    // A block's command for every block in its window has none.
    assert_eq!(find("block.close_all").unwrap().scope, Scope::Blocks);
    assert!(find("app.close_all").is_none());
}

#[test]
fn twins_are_listed_with_the_namespace_theyre_in() {
    let ids: Vec<&str> = all().map(|spec| spec.id).collect();
    let at = |id| ids.iter().position(|&listed| listed == id).unwrap();
    assert!(at("app.fit") > at("app.quit"), "with the app's");
    assert!(at("app.fit") < at("block.close"), "before the block's");
}

/// What command ids start with, as they're written in quotes.
const ID_STARTS: [&str; 7] = [
    "\"block.",
    "\"window.",
    "\"app.",
    "\"cast.",
    "\"output.",
    "\"screen.",
    "\"cli.",
];

/// Written as an id is, but no command's or event's, and what each is.
const NOT_IDS: &[(&str, &str)] = &[
    ("window.json", "the file windows' places are kept in"),
    ("cast.rs", "the file a block's casting is in"),
    (
        "screen.rs",
        "the file a window's moving between screens is in",
    ),
];

/// Every id written in quotes in `text`, by what it starts with: not those
/// ending in a dot, which start ids.
fn ids_in(text: &str) -> Vec<&str> {
    let mut ids = Vec::new();
    for start in ID_STARTS {
        for (at, _) in text.match_indices(start) {
            let rest = &text[at + 1..];
            let end = rest
                .find(|c: char| !(c.is_ascii_lowercase() || c == '_' || c == '.'))
                .unwrap_or(rest.len());
            if rest[end..].starts_with('"') && !rest[..end].ends_with('.') {
                ids.push(&rest[..end]);
            }
        }
    }
    ids
}

/// The Rust files under `folder`, but for tests, which run some commands
/// that aren't.
fn sources(folder: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if !path.ends_with("tests") {
                sources(&path, files);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            files.push(path);
        }
    }
}

#[test]
fn every_id_written_is_a_commands_or_an_events_or_their_namespace() {
    let mut files = Vec::new();
    sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    assert!(files.len() > 100, "the app's files");
    let mut unknown = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file).unwrap();
        for id in ids_in(&text) {
            // Those this system hasn't are written all the same.
            let known = defined(id).is_some()
                || all().any(|spec| spec.namespace() == id)
                || kinds::find(id).is_some()
                || NOT_IDS.iter().any(|&(not, _)| not == id);
            if !known {
                unknown.push(format!("{}: {id}", file.display()));
            }
        }
    }
    assert!(unknown.is_empty(), "no command or event: {unknown:#?}");
    let text = r#"Run::command("app.quit") "block.nope"; "window." "app.Quit" "cli.ls"#;
    assert_eq!(ids_in(text), ["block.nope", "app.quit"]);
}

#[test]
fn every_command_is_found_by_its_id() {
    for spec in all() {
        let found = find(spec.id).unwrap_or_else(|| panic!("{} found", spec.id));
        assert!(std::ptr::eq(found, spec), "{} is itself", spec.id);
    }
}

#[test]
fn an_id_no_command_has_finds_none() {
    let id = all().next().unwrap().id;
    for missing in [
        "",
        "app",
        "no.such.command",
        &id.to_uppercase(),
        &format!("{id}.more"),
        &format!(" {id}"),
    ] {
        assert!(find(missing).is_none(), "{missing:?}");
    }
}
