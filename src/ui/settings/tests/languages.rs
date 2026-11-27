use gpui::{TestAppContext, VisualTestContext, point, px, size};

use super::*;
use crate::ui::testing::{self, click, drag, drag_by, open_settings, press, shows};

fn list(codes: &[&str]) -> Vec<String> {
    codes.iter().map(|&code| code.to_owned()).collect()
}

#[test]
fn a_language_moves_up_or_down_one() {
    let chosen = list(&["eng", "fre", "ger"]);
    assert_eq!(moved(&chosen, 1, 0), list(&["fre", "eng", "ger"]));
    assert_eq!(moved(&chosen, 1, 2), list(&["eng", "ger", "fre"]));
    assert_eq!(moved(&chosen, 0, 0), chosen, "the first stays");
    assert_eq!(moved(&chosen, 2, 2), chosen, "and the last");
}

#[test]
fn a_language_dragged_takes_the_place_it_is_dropped_on() {
    let chosen = list(&["eng", "fre", "ger", "jpn"]);
    assert_eq!(moved(&chosen, 3, 0), list(&["jpn", "eng", "fre", "ger"]));
    assert_eq!(moved(&chosen, 0, 3), list(&["fre", "ger", "jpn", "eng"]));
    assert_eq!(moved(&chosen, 1, 2), list(&["eng", "ger", "fre", "jpn"]));
}

/// The names of the languages `query` finds, none chosen.
fn found(query: &str) -> Vec<&'static str> {
    offered(&[], query)
        .into_iter()
        .map(|(_, name)| name)
        .collect()
}

#[test]
fn the_menu_finds_languages_by_name_or_code_those_starting_with_it_first() {
    assert_eq!(
        offered(&[], "").len(),
        languages().len(),
        "all, for nothing"
    );
    assert_eq!(found("ger"), ["German"]);
    assert_eq!(found("de"), ["German"], "by any of its codes");
    assert_eq!(found("fr"), ["French", "Afrikaans"], "then within names");
    assert_eq!(found("  ARA "), ["Arabic", "Gujarati", "Marathi"]);
    assert_eq!(
        found("nor"),
        ["Norwegian", "Norwegian Bokmål", "Norwegian Nynorsk"]
    );
    let within = found("ian");
    assert!(within.len() > 10 && within.iter().all(|name| name.contains("ian")));
    assert!(within.is_sorted(), "A to Z");
    assert!(found("xyz").is_empty());

    let names = offered(&list(&["ara"]), "ara");
    assert_eq!(
        names,
        [("guj", "Gujarati"), ("mar", "Marathi")],
        "not chosen"
    );
}

/// A pane's list as tests reach it: the pane, its Add Language button,
/// its menu's rows for Afrikaans, Arabic and Gujarati and what says none
/// matches, its first three languages' rows, and the languages it has.
type Reached = ([&'static str; 9], fn(&Settings) -> Vec<String>);

#[gpui::test]
fn languages_are_found_by_typing_and_dragged_into_their_order(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    // Tall enough for every row.
    settings.simulate_resize(size(px(720.), px(1800.)));
    let lists: [Reached; 2] = [
        (
            [
                "pane-Audio",
                "audio-languages-add",
                "audio-languages-afr",
                "audio-languages-ara",
                "audio-languages-guj",
                "audio-languages-none",
                "audio-languages-row-0",
                "audio-languages-row-1",
                "audio-languages-row-2",
            ],
            |s| s.languages.audio.clone(),
        ),
        (
            [
                "pane-Subtitles",
                "subtitle-languages-add",
                "subtitle-languages-afr",
                "subtitle-languages-ara",
                "subtitle-languages-guj",
                "subtitle-languages-none",
                "subtitle-languages-row-0",
                "subtitle-languages-row-1",
                "subtitle-languages-row-2",
            ],
            |s| s.languages.subtitles.clone(),
        ),
    ];
    for (
        [
            pane,
            add,
            afrikaans,
            arabic,
            gujarati,
            none,
            first,
            second,
            third,
        ],
        languages,
    ) in lists
    {
        let chosen =
            |cx: &mut VisualTestContext| cx.update(|_, cx| languages(cx.global::<Settings>()));
        let add_typed = |cx: &mut VisualTestContext, typed: &str| {
            click(cx, add);
            cx.simulate_input(typed);
            cx.run_until_parked();
        };
        click(&mut settings, pane);

        add_typed(&mut settings, "ara");
        assert!(shows(&mut settings, arabic) && shows(&mut settings, gujarati));
        assert!(!shows(&mut settings, afrikaans), "{pane}: narrowed");
        press(&mut settings, "enter");
        assert_eq!(chosen(&mut settings), ["ara"], "{pane}: the first added");
        assert!(!shows(&mut settings, gujarati), "{pane}: and the menu shut");

        add_typed(&mut settings, "xyz");
        assert!(shows(&mut settings, none), "{pane}: says none matches");
        press(&mut settings, "enter");
        assert!(shows(&mut settings, none), "{pane}: adding nothing");
        press(&mut settings, "escape");
        assert!(!shows(&mut settings, none), "{pane}: escape shuts it");
        assert_eq!(chosen(&mut settings), ["ara"], "{pane}: as it was");

        add_typed(&mut settings, "fr");
        press(&mut settings, "enter");
        add_typed(&mut settings, "ger");
        press(&mut settings, "enter");
        assert_eq!(chosen(&mut settings), ["ara", "fre", "ger"], "{pane}");

        drag(&mut settings, third, first);
        assert_eq!(chosen(&mut settings), ["ger", "ara", "fre"], "{pane}: up");
        drag(&mut settings, first, second);
        assert_eq!(chosen(&mut settings), ["ara", "ger", "fre"], "{pane}: down");
        drag_by(&mut settings, second, point(px(40.), px(0.)));
        assert_eq!(
            chosen(&mut settings),
            ["ara", "ger", "fre"],
            "{pane}: on itself"
        );
    }
}
