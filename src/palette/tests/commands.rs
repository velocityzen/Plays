use serde_json::json;

use super::*;
use crate::palette::lookup::tests::{Told, window};

fn entry(id: &str) -> Entry {
    let spec = api::find(id).unwrap();
    Entry {
        spec,
        group: group(spec),
        keys: Vec::new(),
        state: State::Nothing,
    }
}

fn ids(rows: &[Row], entries: &[Entry]) -> Vec<&'static str> {
    rows.iter().map(|row| entries[row.index].spec.id).collect()
}

#[test]
fn what_a_command_changes_is_shown_as_a_check_or_what_it_is() {
    assert_eq!(State::of(&json!(true)), State::On);
    assert_eq!(State::of(&json!(false)), State::Nothing);
    assert_eq!(State::of(&json!("16:9")), State::Is("16:9".to_owned()));
    assert_eq!(State::of(&json!("")), State::Nothing);
    assert_eq!(State::of(&json!(1.5)), State::Is("1.5".to_owned()));
    assert_eq!(
        State::of(&json!({"id": "a", "name": "Speakers"})),
        State::Is("Speakers".to_owned())
    );
    assert_eq!(State::of(&json!({"id": "a"})), State::Nothing);
    assert_eq!(State::of(&json!(null)), State::Nothing);
}

#[test]
fn it_lists_what_can_run_with_its_keys_and_how_it_is() {
    let mut told = Told::default()
        .cannot("window.new")
        .keys("block.playback.loop.toggle", &["l", "secondary-l"])
        .state("block.playback.loop.toggle", json!(true));
    let here = window("w1");
    let entries = entries(&here, &mut told);
    let listed: Vec<&str> = entries.iter().map(|entry| entry.spec.id).collect();
    assert!(!listed.contains(&"window.new"), "it can't run");
    assert!(!listed.contains(&COMMAND), "the palette's own");
    assert!(
        !listed.contains(&"block.inspect"),
        "a query, which only reads"
    );
    assert!(listed.contains(&"app.quit"));
    let looping = entries
        .iter()
        .find(|entry| entry.spec.id == "block.playback.loop.toggle")
        .unwrap();
    assert_eq!(
        looping.keys,
        [hotkeys::display("l"), hotkeys::display("secondary-l")],
        "as the menus show them"
    );
    assert_eq!(looping.state, State::On);
    let aimed_at = |id: &str| {
        told.asked
            .iter()
            .find(|(asked, _)| asked == id)
            .map(|(_, target)| target.clone())
    };
    assert_eq!(aimed_at("block.playback.loop.toggle"), Some(here));
    assert_eq!(
        aimed_at("app.playback.seek"),
        Some(Target::default()),
        "every window's, aimed at none"
    );
    assert_eq!(aimed_at("window.new"), None, "it can't run");
}

#[test]
fn a_command_for_the_app_or_every_block_is_aimed_at_none() {
    let here = window("w1");
    let aimed_at = |id: &str| aimed(api::find(id).unwrap(), &here);
    assert_eq!(aimed_at("block.playback.loop.toggle"), here);
    assert_eq!(aimed_at("window.playback.seek"), here);
    assert_eq!(aimed_at("app.playback.seek"), Target::default());
    assert_eq!(aimed_at("app.quit"), Target::default());
}

#[test]
fn with_nothing_typed_those_run_lately_go_first_the_latest_first() {
    let entries = [
        entry("app.quit"),
        entry("window.new"),
        entry("block.playback.loop.toggle"),
    ];
    let recents = [
        "block.playback.loop.toggle".to_owned(),
        "app.quit".to_owned(),
    ];
    assert_eq!(
        ids(&order("", &entries, &recents), &entries),
        ["block.playback.loop.toggle", "app.quit", "window.new"]
    );
    assert_eq!(
        ids(&order("  ", &entries, &[]), &entries),
        ["app.quit", "window.new", "block.playback.loop.toggle"],
        "as they're listed"
    );
}

#[test]
fn typing_finds_the_best_first_those_run_lately_before_those_found_as_well() {
    let entries = [
        entry("block.playback.seek"),
        entry("window.playback.seek"),
        entry("app.playback.seek"),
        entry("app.quit"),
    ];
    assert_eq!(
        ids(&order("seek", &entries, &[]), &entries),
        [
            "block.playback.seek",
            "window.playback.seek",
            "app.playback.seek"
        ]
    );
    let recents = ["app.playback.seek".to_owned()];
    assert_eq!(
        ids(&order("seek", &entries, &recents), &entries),
        [
            "app.playback.seek",
            "block.playback.seek",
            "window.playback.seek"
        ]
    );
    let rows = order("loop", &[entry("block.playback.loop.toggle")], &[]);
    assert_eq!(
        rows[0].offsets,
        [0, 1, 2, 3],
        "the letters found in its title"
    );
}
