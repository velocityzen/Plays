use gpui::div;

use super::*;
use crate::settings::window::form::{Row, group, row};

fn found(finder: &Finder, texts: &[&str]) -> bool {
    finder.finds(texts.iter().copied())
}

#[test]
fn each_word_typed_is_found_in_one_of_the_texts_whatever_its_case() {
    let texts = ["Black out other screens", "While a window is full screen"];
    assert!(found(&Finder::new("black SCREENS"), &texts));
    assert!(found(&Finder::new("  out   full "), &texts), "across them");
    assert!(found(&Finder::new("scree"), &texts), "part of a word");
    assert!(!found(&Finder::new("black volume"), &texts), "every word");
    assert!(Finder::new(" \t").is_empty());
    assert!(found(&Finder::new(""), &texts), "nothing typed finds all");
}

#[test]
fn the_words_in_a_name_are_left_out_for_what_is_under_it() {
    let finder = Finder::new("Audio volume");
    assert_eq!(finder.under("Audio"), Finder::new("volume"));
    assert_eq!(finder.under("Playback"), finder, "none in it");
    assert!(finder.under("Audio volume").is_empty(), "all in it");
}

fn texts(groups: &[Group]) -> Vec<(Option<&str>, Vec<&str>)> {
    groups
        .iter()
        .map(|group| {
            let labels = group.rows.iter().map(|row| row.text[0].as_ref()).collect();
            (group.title, labels)
        })
        .collect()
}

fn groups() -> Vec<Group> {
    vec![
        group(
            None,
            vec![
                row("Theme", None, div()),
                row("Volume", Some("Past full is louder".into()), div()),
            ],
        ),
        group(
            Some("Over the video"),
            vec![
                row("Controls", None, div()),
                Row::custom(div(), ["Notes", "What a shortcut changed"]),
            ],
        ),
        group(Some("Empty window"), vec![row("Screensaver", None, div())]),
    ]
}

#[test]
fn a_panes_groups_narrow_to_the_rows_found_dropping_those_with_none() {
    assert_eq!(
        texts(&narrow(groups(), &Finder::new("LOUD"))),
        [(None, vec!["Volume"])],
        "by a hint"
    );
    assert_eq!(
        texts(&narrow(groups(), &Finder::new("shortcut"))),
        [(Some("Over the video"), vec!["Notes"])],
        "by a row's own text"
    );
    assert_eq!(
        texts(&narrow(groups(), &Finder::new("video"))),
        [(Some("Over the video"), vec!["Controls", "Notes"])],
        "a heading found shows all its rows"
    );
    assert_eq!(
        texts(&narrow(groups(), &Finder::new("video notes"))),
        [(Some("Over the video"), vec!["Notes"])],
        "the words left found in its rows"
    );
    assert_eq!(
        texts(&narrow(groups(), &Finder::new(""))),
        texts(&groups()),
        "nothing typed, all"
    );
    assert!(narrow(groups(), &Finder::new("cast")).is_empty());
}
