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

/// A block's command with twins makes them from its own parts: its name,
/// its title, its keywords with "every" and "all", its arguments and its
/// events. What they say and their keys are their own.
#[test]
fn a_blocks_commands_twins_are_made_from_its_own_parts() {
    let block = find("block.audio.volume_up").unwrap();
    let window = find("window.audio.volume_up").unwrap();
    let every = find("app.audio.volume_up").unwrap();
    assert_eq!(
        (window.title, every.title),
        ("Volume Up in Window", "Volume Up in Every Window")
    );
    assert_eq!(
        window.description,
        "Turn up the volume of every file in the window, and unmute each one. Each volume goes up \
         from its own level."
    );
    assert_eq!(
        every.description,
        "Turn up the volume of every file in every window, and unmute each one. Each volume goes \
         up from its own level."
    );
    for twin in [window, every] {
        assert_eq!(twin.keywords, ["every", "all", "louder", "sound"]);
        assert_eq!(twin.tells, block.tells);
        assert!(twin.args.is_empty());
        assert!(twin.state.is_none(), "no block's to read");
        assert_eq!(twin.reach, Reach::NotTyping);
        assert!(matches!(twin.run, Run::EachBlock(_)), "{}", twin.id);
    }
    assert_eq!(block.keys, ["up"]);
    assert!(window.keys.is_empty());
    assert_eq!(every.keys, ["shift-up"]);

    // One that does it its own way, given the block's arguments.
    let block = find("block.audio.set_volume").unwrap();
    for id in ["window.audio.set_volume", "app.audio.set_volume"] {
        let twin = find(id).unwrap();
        let args = |spec: &Spec| spec.args.iter().map(Arg::describe).collect::<Vec<_>>();
        assert_eq!(args(twin), args(block), "{id}");
        assert!(matches!(twin.run, Run::BlocksWith(_)), "{id}");
    }
}

/// Twins are made whatever their block's command is called or says, its
/// id with no namespace, its description naming no window. Words it has
/// already aren't added again. What only its block has, they haven't:
/// what it hands back, its state, and keys that work while typing.
#[test]
fn twins_are_made_whatever_their_command_is_called_or_says() {
    let odd = Spec::block("odd", "Odd One", "Nothing much.", |_, _, _| {})
        .keywords(&["all", "strange"])
        .reach(Reach::Files)
        .state(|_, _| Ok(Value::Null))
        .returns("Its own.")
        .in_window("Done to each, wherever it is.");
    for twin in odd.twins() {
        assert_eq!(twin.reach, Reach::NotTyping, "{}", twin.id);
        assert!(
            twin.state.is_none() && twin.returns.is_none(),
            "{}",
            twin.id
        );
    }
    let made: Vec<_> = (odd.twins())
        .map(|twin| (twin.id, twin.title, twin.description, twin.keywords))
        .collect();
    let keywords: &[&str] = &["every", "all", "strange"];
    assert_eq!(
        made,
        [
            (
                "window.odd",
                "Odd One in Window",
                "Done to each, wherever it is.",
                keywords
            ),
            (
                "app.odd",
                "Odd One in Every Window",
                "Done to each, wherever it is.",
                keywords
            ),
        ]
    );
    // One that has none, none.
    let alone = Spec::block("block.alone", "Alone", "Nothing.", |_, _, _| {});
    assert_eq!(alone.twins().count(), 0);
}

/// One whose block's command takes arguments can't do the same to each
/// block: it says how it does it.
#[test]
#[should_panic(expected = "only a block's command with no arguments")]
fn a_blocks_command_with_arguments_isnt_done_alike_to_each() {
    let _ = Spec::block_with(
        "block.given",
        "Given",
        "Given something.",
        &[],
        |_, _, _, _| Ok(Value::Null),
    )
    .in_window("Given something, in {window}.");
}

/// Each twin says where it acts: in the window, or in every window.
#[test]
fn each_twin_says_where_it_acts() {
    let mut twins = 0;
    for twin in written().flat_map(Spec::twins) {
        let place = match twin.scope {
            Scope::Blocks => "the window",
            _ => "every window",
        };
        let said = twin.description;
        assert!(
            said.contains(place) && !said.contains(WINDOW),
            "{}: {said}",
            twin.id
        );
        twins += 1;
    }
    assert_eq!(
        twins,
        2 * written().filter(|spec| spec.in_window.is_some()).count()
    );
    assert!(twins > 0);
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
