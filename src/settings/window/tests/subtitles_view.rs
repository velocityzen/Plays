//! The Subtitles pane.

use gpui::{SharedString, TestAppContext, px, size};

use super::SettingsView;
use crate::testing::{self, click, find, open_settings, painted, shows};

#[gpui::test]
fn picking_a_font_shuts_its_menu(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    // Tall enough for every row.
    settings.simulate_resize(size(px(720.), px(1800.)));
    click(&mut settings, "pane-Subtitles");
    // The menu's first row, System.
    assert!(!shows(&mut settings, "0"), "shut");
    click(&mut settings, "subtitle-font");
    assert!(shows(&mut settings, "0"), "open");
    click(&mut settings, "0");
    assert!(!shows(&mut settings, "0"), "shut once picked");
}

#[gpui::test]
fn a_long_font_name_is_cut_short_and_its_sample_shows(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    settings.simulate_resize(size(px(720.), px(1800.)));
    click(&mut settings, "pane-Subtitles");
    // As long as some families' names are, after a short one.
    let long = "DINNextRoundedLTW01-Regular Extended Display";
    settings.update(|window, cx| {
        let view = window.root::<SettingsView>().flatten().unwrap();
        view.update(cx, |view, _| {
            view.font_menu.fonts = [SharedString::from("Didot"), long.into()].into();
        });
    });
    click(&mut settings, "subtitle-font");
    let menu = find(&mut settings, "font-menu");
    let drawn = painted(&mut settings);
    for row in ["1", "2"] {
        let row = find(&mut settings, row);
        assert!(
            menu.contains(&row.origin) && row.right() <= menu.right(),
            "{row:?} in {menu:?}"
        );
        let in_row: Vec<_> = drawn
            .iter()
            .filter(|(_, at)| row.contains(&at.center()))
            .collect();
        let sample = in_row.iter().find(|(text, _)| text == "Aa");
        assert!(
            sample.is_some_and(|(_, at)| at.right() <= row.right()),
            "{in_row:?} in {row:?}"
        );
    }
    let names: Vec<_> = drawn.iter().map(|(text, _)| text.as_ref()).collect();
    assert!(names.contains(&"Didot"), "{names:?}");
    assert!(
        names
            .iter()
            .any(|name| name.ends_with('…') && long.starts_with(name.trim_end_matches('…'))),
        "cut short: {names:?}"
    );
}
