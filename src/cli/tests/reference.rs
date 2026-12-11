use std::collections::{HashMap, HashSet};

use super::*;

/// What a heading of the reference heads.
#[derive(Debug, PartialEq)]
enum Heads<'a> {
    Command(&'a str),
    Event(&'a str),
    Part,
}

/// What each heading of `text` heads, by its anchor: a command, its id
/// under its title; an event, by its type; or a part of the reference.
fn headings(text: &str) -> HashMap<String, Heads<'_>> {
    let lines: Vec<&str> = text.lines().collect();
    let mut anchors = Anchors::default();
    let mut headings = HashMap::new();
    for (at, line) in lines.iter().enumerate() {
        if !line.starts_with('#') {
            continue;
        }
        let heading = line.trim_start_matches('#').trim_start();
        let under = lines.get(at + 2).copied().unwrap_or_default();
        let heads = match under.strip_prefix('`').and_then(|id| id.split_once("`: ")) {
            Some((id, _)) => Heads::Command(id),
            None if line.starts_with("#### ") => Heads::Event(heading),
            None => Heads::Part,
        };
        headings.insert(anchors.next(heading), heads);
    }
    headings
}

/// The ids `line` links to, each with its anchor.
fn links(line: &str) -> Vec<(&str, &str)> {
    line.split("[`")
        .skip(1)
        .filter_map(|link| {
            let (id, rest) = link.split_once("`](#")?;
            Some((id, rest.split_once(')')?.0))
        })
        .collect()
}

#[test]
fn what_causes_an_event_links_to_commands_and_what_a_command_causes_to_events() {
    let text = reference();
    let headings = headings(&text);
    let mut linked = 0;
    for line in text.lines() {
        let (rest, commands) = if let Some(rest) = line.strip_prefix("- Caused by: ") {
            (rest, true)
        } else if let Some(rest) = line.strip_prefix("- Events: ") {
            (rest, false)
        } else {
            continue;
        };
        for (id, anchor) in links(rest) {
            let meant = if commands {
                Heads::Command(id)
            } else {
                Heads::Event(id)
            };
            assert_eq!(headings.get(anchor), Some(&meant), "#{anchor}, in {line}");
            linked += 1;
        }
    }
    assert!(linked > 300, "{linked}");
}

#[test]
fn each_command_is_linked_by_the_anchor_of_its_own_heading() {
    let text = reference();
    let headings = headings(&text);
    let anchors = command_anchors();
    assert_eq!(anchors.len(), commands().count());
    for spec in commands() {
        let anchor = &anchors[spec.id];
        assert_eq!(
            headings.get(anchor.as_str()),
            Some(&Heads::Command(spec.id)),
            "#{anchor}"
        );
    }
    assert_eq!(anchors["block.playback.play_pause"], "playpause");
}

#[test]
fn a_command_an_event_has_the_id_of_is_linked_to_the_command_and_the_event_to_the_event() {
    let events: HashSet<&str> = kinds::all().map(|(_, kind)| kind.name).collect();
    let shared: Vec<&str> = commands()
        .map(|spec| spec.id)
        .filter(|id| events.contains(id))
        .collect();
    assert!(
        shared.contains(&"app.quit") && shared.contains(&"window.full_screen.off"),
        "{shared:?}"
    );
    let text = reference();
    let headings = headings(&text);
    let anchors = command_anchors();
    for id in shared {
        let anchor = &anchors[id];
        assert_eq!(
            headings.get(anchor.as_str()),
            Some(&Heads::Command(id)),
            "#{anchor}"
        );
    }
    assert_eq!(anchors["app.quit"], "quit-plays");
    assert_eq!(anchors["window.full_screen.off"], "exit-full-screen");
    assert!(
        text.contains(
            "- Caused by: [`window.full_screen.toggle`](#full-screen), \
             [`window.full_screen.off`](#exit-full-screen), or "
        ),
        "the event names the command that causes it"
    );
    assert!(
        text.contains("- Events: [`window.full_screen.off`](#windowfull_screenoff).\n"),
        "and the command the event it causes"
    );
}
