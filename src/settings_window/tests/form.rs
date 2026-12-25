//! The rows Settings' panes are made of, by keyboard.

use gpui::prelude::*;
use gpui::{TestAppContext, VisualTestContext, div};

use super::{Row, row, row_for};
use crate::settings::fields::setting;
use crate::settings::{Rgb, Save, Settings, Visualizer};
use crate::testing::{self, click, open_settings, press, tab_to};

#[gpui::test]
fn arrows_pick_the_color_before_or_after_the_one_picked(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let color =
        |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().subtitles.color);
    let (white, yellow, green) = (Rgb(0xffffff), Rgb(0xffd60a), Rgb(0x30d158));
    click(&mut settings, "pane-Subtitles");
    tab_to(&mut settings, "subtitle-color");

    press(&mut settings, "left");
    assert_eq!(color(&mut settings), white, "the first stays");
    press(&mut settings, "right");
    assert_eq!(color(&mut settings), yellow);
    press(&mut settings, "down");
    assert_eq!(color(&mut settings), green);
    press(&mut settings, "up");
    assert_eq!(color(&mut settings), yellow);
    press(&mut settings, "alt-right");
    assert_eq!(color(&mut settings), yellow, "not with a modifier");

    // From a color not among them, the first.
    settings.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.subtitles.color = Rgb(0x123456));
    });
    press(&mut settings, "right");
    assert_eq!(color(&mut settings), white);
}

/// The options `select` lists, and the one checked among them.
#[gpui::test]
fn a_select_lists_its_options_and_left_alone_changes_nothing(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let picked = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().music_mode);
    let rows = ["visualizer-None", "visualizer-Speaker", "visualizer-Wave"];
    let listed =
        |cx: &mut VisualTestContext| rows.iter().filter(|row| testing::shows(cx, row)).count();
    click(&mut settings, "pane-Music");
    let before = picked(&mut settings);
    assert_eq!(listed(&mut settings), 0, "closed at first");
    for leave in ["escape", "click"] {
        click(&mut settings, "visualizer");
        assert_eq!(listed(&mut settings), rows.len());
        match leave {
            "escape" => press(&mut settings, "escape"),
            _ => click(&mut settings, "pane-Audio"),
        }
        assert_eq!(listed(&mut settings), 0, "{leave}");
        assert_eq!(picked(&mut settings), before, "{leave}");
        assert!(testing::shows(&mut settings, "visualizer"), "and no more");
    }
}

#[gpui::test]
fn a_select_is_picked_from_by_keyboard(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let picked = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| cx.global::<Settings>().music_mode.visualizer)
    };
    click(&mut settings, "pane-Music");
    tab_to(&mut settings, "visualizer");
    press(&mut settings, "enter");
    press(&mut settings, "down");
    press(&mut settings, "enter");
    assert_eq!(picked(&mut settings), Visualizer::None, "the first");
    assert!(!testing::shows(&mut settings, "visualizer-None"));
}

fn found_by(row: &Row) -> Vec<&str> {
    row.text.iter().map(AsRef::as_ref).collect()
}

#[test]
fn a_row_is_found_by_its_label_its_hint_and_its_settings_choices() {
    assert_eq!(
        found_by(&row_for(
            &setting::THEME,
            Some("Light or dark".into()),
            div()
        )),
        ["Theme", "Light or dark", "System", "Dark", "Light"]
    );
    let row = row("Volume", None, div())
        .found_by(["loud"])
        .wrapped(|row| div().child(row).into_any_element());
    assert_eq!(found_by(&row), ["Volume", "loud"], "wrapped, the same");
}
