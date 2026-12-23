use gpui::{
    Bounds, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px,
    size,
};

use super::*;
use crate::settings::fields::setting;
use crate::testing::{
    self, click, drag, drag_by, find, hold_from, lit, open_settings, painted, press, ringed, shows,
    tab_to,
};

fn list(codes: &[&str]) -> Vec<String> {
    codes.iter().map(|&code| code.to_owned()).collect()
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

/// Where `text` is drawn, each time it is.
fn drawn(cx: &mut VisualTestContext, text: &str) -> Vec<Bounds<Pixels>> {
    painted(cx)
        .into_iter()
        .filter(|(painted, _)| painted == text)
        .map(|(_, bounds)| bounds)
        .collect()
}

/// Whether `a` is where `b` is, to within a pixel's rounding.
fn near(a: Point<Pixels>, b: Point<Pixels>) -> bool {
    (a.x - b.x).abs() < px(0.5) && (a.y - b.y).abs() < px(0.5)
}

#[gpui::test]
fn a_language_is_dragged_by_its_whole_row_its_place_left_empty(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    settings.simulate_resize(size(px(720.), px(1800.)));
    settings.update(|_, cx| set(&setting::LANGUAGES_SUBTITLES, list(&["rus", "eng"]), cx));
    click(&mut settings, "pane-Subtitles");
    let row = find(&mut settings, "subtitle-languages-row-1");
    let [name] = drawn(&mut settings, "English")[..] else {
        panic!("English is drawn once, on its row");
    };

    // Not as far as the other row, so let go it stays.
    let by = point(px(60.), px(-12.));
    let at = hold_from(&mut settings, row.center(), by);
    let dragged = find(&mut settings, "dragged-language");
    assert_eq!(dragged.size, row.size, "as wide and tall as its row");
    assert!(
        near(dragged.origin, row.origin + by),
        "moved as far as the mouse from where it was: {dragged:?} from {row:?}"
    );
    let [moved] = drawn(&mut settings, "English")[..] else {
        panic!("English is drawn once, on the row dragged: its place is empty");
    };
    assert!(
        near(moved.origin, name.origin + by) && moved.size == name.size,
        "its name as on its row, on one line: {moved:?}, was {name:?}"
    );
    assert_eq!(
        drawn(&mut settings, "Russian").len(),
        1,
        "the other row stays as it was"
    );

    settings.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    settings.run_until_parked();
    assert!(
        !shows(&mut settings, "dragged-language"),
        "let go, it's gone"
    );
    assert_eq!(
        drawn(&mut settings, "English"),
        [name],
        "and back on its row, in its place"
    );
}

/// Dragged, a language is drawn in Settings only: a window that draws as
/// it's dragged, as a playing one does every frame, drew it too, where
/// its own mouse was last.
#[gpui::test]
fn a_dragged_language_is_drawn_in_settings_only(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    settings.simulate_resize(size(px(720.), px(1800.)));
    settings.update(|_, cx| set(&setting::LANGUAGES_SUBTITLES, list(&["rus", "eng"]), cx));
    click(&mut settings, "pane-Subtitles");
    let row = find(&mut settings, "subtitle-languages-row-1");

    let at = hold_from(&mut settings, row.center(), point(px(60.), px(-12.)));
    assert!(shows(&mut settings, "dragged-language"), "in Settings");
    assert!(
        !shows(&mut cx, "dragged-language") && drawn(&mut cx, "English").is_empty(),
        "and not in the window drawn as it's dragged"
    );
    settings.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
}

#[gpui::test]
fn the_menus_languages_line_up_with_its_search(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    settings.simulate_resize(size(px(720.), px(1800.)));
    click(&mut settings, "pane-Audio");
    click(&mut settings, "audio-languages-add");
    let search = find(&mut settings, "text-input");
    // What's typed starts inside the search's frame and the room on its
    // sides.
    let typed = search.left() + ComponentSize::default().pick(controls::PADDING) + controls::BORDER;
    for (selector, name) in [
        ("audio-languages-afr", "Afrikaans"),
        ("audio-languages-ara", "Arabic"),
    ] {
        let row = find(&mut settings, selector);
        let [at] = drawn(&mut settings, name)[..] else {
            panic!("{name} is drawn once");
        };
        assert_eq!(
            row.left(),
            search.left(),
            "{name}'s row is as wide as the search"
        );
        assert_eq!(at.left(), typed, "{name} starts where what's typed does");
    }
}

#[gpui::test]
fn keys_go_from_the_search_to_the_languages_it_finds_and_add_one(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    settings.simulate_resize(size(px(720.), px(1800.)));
    let chosen = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| cx.global::<Settings>().languages.audio.clone())
    };
    let rows = ["audio-languages-ara", "audio-languages-guj"];
    click(&mut settings, "pane-Audio");

    tab_to(&mut settings, "audio-languages-add");
    press(&mut settings, "space");
    settings.simulate_input("ara");
    settings.run_until_parked();
    assert!(shows(&mut settings, rows[0]) && shows(&mut settings, rows[1]));
    press(&mut settings, "down");
    assert_eq!(
        lit(&mut settings, &rows),
        Some(rows[0]),
        "↓ from the search"
    );
    press(&mut settings, "down");
    assert_eq!(lit(&mut settings, &rows), Some(rows[1]));
    press(&mut settings, "enter");
    assert_eq!(chosen(&mut settings), ["guj"], "Return adds the one lit");
    assert!(!shows(&mut settings, rows[0]), "and shuts it");
    assert_eq!(
        ringed(&mut settings, &["audio-languages-add"]),
        Some("audio-languages-add"),
        "the keys back on its button"
    );

    press(&mut settings, "enter");
    settings.simulate_input("ara");
    settings.run_until_parked();
    press(&mut settings, "enter");
    assert_eq!(
        chosen(&mut settings),
        ["guj", "ara"],
        "from the search, the first it finds"
    );
}

#[gpui::test]
fn the_search_finds_a_language_chosen_by_its_name(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    settings.update(|_, cx| set(&setting::LANGUAGES_SUBTITLES, list(&["rus", "eng"]), cx));
    click(&mut settings, "pane-Subtitles");
    press(&mut settings, "secondary-f");
    settings.simulate_input("english");
    settings.run_until_parked();
    assert!(shows(&mut settings, "subtitle-languages-row-1"));
    assert!(!shows(&mut settings, "subtitle-languages-row-0"));
}
