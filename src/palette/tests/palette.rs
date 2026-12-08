use std::rc::Rc;

use serde_json::json;

use super::*;
use crate::api::{self, Source};
use crate::palette::asking::{Ask, Choice};
use crate::palette::commands::{State, group};
use crate::palette::lookup::tests::window;
use crate::palette::places::Kind;

const COMMANDS: [&str; 4] = [
    "app.quit",
    "window.new",
    "block.playback.loop.toggle",
    "block.playback.seek",
];

fn commands(recents: &[&str]) -> Palette {
    let entries = COMMANDS
        .iter()
        .map(|id| {
            let spec = api::find(id).unwrap();
            Entry {
                spec,
                group: group(spec),
                keys: Vec::new(),
                state: State::Nothing,
            }
        })
        .collect();
    let recents = recents.iter().map(|&id| id.to_owned()).collect();
    Palette::new(window("w1"), Listing::Commands { entries, recents })
}

fn place(kind: Kind, label: &str) -> Place {
    Place {
        kind,
        label: label.to_owned(),
        detail: None,
        run: Invocation::new("window.focus").in_window(label),
        current: false,
        added: None,
    }
}

fn choice(label: &str, number: u64, current: bool) -> Choice {
    Choice {
        label: label.to_owned(),
        detail: None,
        args: json!({ "number": number }).as_object().unwrap().clone(),
        current,
    }
}

/// Ask for `arg` of `spec` from `choices`.
fn choosing(palette: &mut Palette, spec: &str, arg: &'static str, choices: Vec<Choice>) {
    let spec = api::find(spec).unwrap();
    let question = Question {
        arg,
        prompt: "Pick".to_owned(),
        ask: Ask::Choose(choices),
    };
    palette.ask(spec, Map::new(), Vec::new(), question);
    palette.filter("");
}

#[test]
fn with_nothing_typed_each_group_is_under_its_heading_those_run_lately_under_recent() {
    let palette = commands(&["block.playback.seek"]);
    let sections = palette.sections();
    assert_eq!(sections[0].0, RECENT_HEADING);
    assert_eq!(sections[0].1, ["block.playback.seek"]);
    assert!(palette.headed());
    let headings: Vec<&str> = sections
        .iter()
        .map(|(heading, _)| heading.as_str())
        .collect();
    let mut unique = headings.clone();
    unique.dedup();
    assert_eq!(headings, unique, "a heading once over each group");
}

#[test]
fn typing_takes_the_headings_away_and_lists_what_it_finds() {
    let mut palette = commands(&[]);
    palette.filter("loop");
    assert!(!palette.headed());
    assert_eq!(palette.listed(), ["block.playback.loop.toggle"]);
    assert_eq!(
        palette.picked().as_deref(),
        Some("block.playback.loop.toggle")
    );
    palette.filter("zzzz");
    assert!(palette.listed().is_empty());
    assert!(matches!(palette.pick(""), Pick::Nothing));
}

#[test]
fn the_arrows_go_round_and_up_to_a_first_row_shows_its_heading() {
    let mut palette = commands(&[]);
    let rows = palette.rows.len();
    assert_eq!(palette.selected, 0);
    let line = palette.select_previous();
    assert_eq!(palette.selected, rows - 1, "from the first to the last");
    assert_eq!(palette.lines[line], Line::Row(rows - 1));
    palette.select_next();
    assert_eq!(palette.selected, 0, "from the last to the first");
    let first_under = palette
        .lines
        .windows(2)
        .rposition(|pair| matches!(pair, [Line::Heading(_), Line::Row(_)]))
        .unwrap();
    let Line::Row(row) = palette.lines[first_under + 1] else {
        unreachable!();
    };
    palette.select(row + 1);
    let line = palette.select(row);
    assert_eq!(line, first_under, "going up, its heading");
    assert!(palette.point_at(0));
    assert!(!palette.point_at(0), "picked already");
}

#[test]
fn a_command_picked_goes_on_with_nothing_given_and_a_place_goes_there() {
    let mut palette = commands(&[]);
    palette.filter("new window");
    let Pick::GoOn { spec, args, asked } = palette.pick("") else {
        panic!("it goes on with the command");
    };
    assert_eq!(spec.id, "window.new");
    assert!(args.is_empty() && asked.is_empty());

    let places = vec![place(Kind::Window, "w1"), place(Kind::Window, "w2")];
    let mut palette = Palette::new(window("w1"), Listing::Places(places));
    assert!(!palette.lists_commands());
    palette.select_next();
    let Pick::Go(run) = palette.pick("") else {
        panic!("it goes to the place");
    };
    assert_eq!(run, Invocation::new("window.focus").in_window("w2"));
    assert_eq!(palette.selected_spec().map(|spec| spec.id), None);
}

#[test]
fn a_choice_picked_now_is_the_row_picked_and_picking_one_gives_its_arguments() {
    let mut palette = commands(&[]);
    let choices = vec![
        choice("Off", 0, false),
        choice("English", 1, false),
        choice("French", 2, true),
    ];
    choosing(
        &mut palette,
        "block.subtitles.select_track",
        "number",
        choices,
    );
    assert!(!palette.headed(), "no headings while asking");
    assert_eq!(palette.picked().as_deref(), Some("French"));
    assert_eq!(palette.current(), ["French"]);
    palette.filter("eng");
    assert_eq!(palette.listed(), ["English"]);
    let Pick::GoOn { spec, args, asked } = palette.pick("eng") else {
        panic!("it goes on with the choice");
    };
    assert_eq!(spec.id, "block.subtitles.select_track");
    assert_eq!(args["number"], json!(1));
    assert_eq!(asked, ["number"]);
}

#[test]
fn what_is_typed_that_wont_do_says_why_until_typing_again() {
    let mut palette = commands(&[]);
    let spec = api::find("block.playback.seek").unwrap();
    let read = |typed: &str| {
        typed
            .parse::<f64>()
            .map(|seconds| json!(seconds))
            .map_err(|_| "Type a time".to_owned())
    };
    let question = Question {
        arg: "time",
        prompt: "A time".to_owned(),
        ask: Ask::Type(Rc::new(read)),
    };
    palette.ask(spec, Map::new(), Vec::new(), question);
    palette.filter("soon");
    assert!(palette.listed().is_empty(), "nothing to pick from");
    assert!(matches!(palette.pick("soon"), Pick::Nothing));
    assert_eq!(palette.error(), Some("Type a time"));
    palette.filter("90");
    assert_eq!(palette.error(), None, "typing takes it away");
    let Pick::GoOn { args, asked, .. } = palette.pick("90") else {
        panic!("it goes on with the time");
    };
    assert_eq!(args["time"], json!(90.0));
    assert_eq!(asked, ["time"]);
}

#[test]
fn what_runs_is_aimed_at_its_window_unless_its_the_apps() {
    let palette = commands(&[]);
    let looping = api::find("block.playback.loop.toggle").unwrap();
    assert_eq!(
        palette.invocation(looping, Map::new()),
        Invocation::new("block.playback.loop.toggle")
            .in_window("w1")
            .from(Source::Palette)
    );
    let seek = api::find("app.playback.seek").unwrap();
    let mut args = Map::new();
    args.insert("time".to_owned(), json!(90.0));
    assert_eq!(
        palette.invocation(seek, args),
        Invocation::new("app.playback.seek")
            .with_args(json!({"time": 90.0}))
            .from(Source::Palette)
    );
}

#[test]
fn changing_keys_lists_them_takes_one_picked_and_goes_back_to_the_command() {
    let mut palette = commands(&[]);
    palette.filter("loop");
    let spec = palette.selected_spec().unwrap();
    palette.start_changing(spec, vec!["l".to_owned()]);
    assert_eq!(palette.changing(), Some("block.playback.loop.toggle"));
    assert_eq!(palette.selected_spec().map(|spec| spec.id), None);
    assert_eq!(
        palette.sections(),
        [(KEYS_HEADING.to_owned(), vec!["l".to_owned()])]
    );

    palette.keys_added(
        vec!["l".to_owned(), "k".to_owned()],
        Some("Play or Pause".to_owned()),
    );
    assert_eq!(palette.picked().as_deref(), Some("k"), "the one added");
    assert_eq!(
        palette.changing.as_ref().unwrap().note.as_deref(),
        Some("Play or Pause")
    );
    assert!(matches!(palette.pick(""), Pick::Remove(key) if key == "k"));
    palette.key_removed(vec!["l".to_owned()]);
    assert_eq!(palette.listed(), ["l"]);
    assert_eq!(palette.changing.as_ref().unwrap().note, None);

    let keys = |command: &str| {
        if command == "block.playback.loop.toggle" {
            vec!["l".to_owned()]
        } else {
            Vec::new()
        }
    };
    assert!(palette.stop_changing(keys, "").is_some());
    assert_eq!(palette.changing(), None);
    assert!(palette.headed(), "the commands, under their headings");
    assert_eq!(
        palette.picked().as_deref(),
        Some("block.playback.loop.toggle")
    );
    let Listing::Commands { entries, .. } = &palette.listing else {
        unreachable!();
    };
    let looping = entries
        .iter()
        .find(|entry| entry.spec.id == spec.id)
        .unwrap();
    assert_eq!(looping.keys, [crate::hotkeys::display("l")]);
    assert_eq!(palette.stop_changing(keys, ""), None, "not changing");
}
