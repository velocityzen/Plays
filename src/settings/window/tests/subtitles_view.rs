//! The Subtitles pane.

use gpui::{SharedString, TestAppContext, VisualTestContext, px, size};

use super::SettingsView;
use crate::settings::{Save, Settings};
use crate::testing::{
    self, click, find, lit, open_settings, painted, press, ringed, shows, tab_to,
};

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

#[gpui::test]
fn keys_go_through_the_fonts_from_the_one_picked_and_pick_one(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    settings.simulate_resize(size(px(720.), px(1800.)));
    click(&mut settings, "pane-Subtitles");
    let font = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| cx.global::<Settings>().subtitles.font.clone())
    };
    // System, and a family this system has, picked.
    let family = settings.update(|window, cx| {
        let family = super::installed_fonts(cx)[0].clone();
        let view = window.root::<SettingsView>().flatten().unwrap();
        view.update(cx, |view, _| view.font_menu.fonts = [family.clone()].into());
        family.to_string()
    });
    let pick_family = |cx: &mut VisualTestContext| {
        let family = family.clone();
        cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.subtitles.font = family));
    };
    let rows = ["0", "1"];
    pick_family(&mut settings);

    tab_to(&mut settings, "subtitle-font");
    press(&mut settings, "space");
    assert!(shows(&mut settings, "0"), "Space opens it");
    assert_eq!(
        lit(&mut settings, &rows),
        None,
        "none lit till the keys go down"
    );
    press(&mut settings, "down");
    assert_eq!(lit(&mut settings, &rows), Some("1"), "the one picked");
    // The menu keeps which row the keys are at: its rows are no tab stops.
    press(&mut settings, "tab shift-tab");
    let on_menu = settings.update(|window, cx| {
        let view = window.root::<SettingsView>().flatten().unwrap();
        let menu = view.read(cx).font_menu.focus.clone();
        menu.is_some_and(|menu| menu.is_focused(window))
    });
    assert!(on_menu, "Tab leaves the keys on the menu");
    press(&mut settings, "down");
    assert_eq!(lit(&mut settings, &rows), Some("1"), "the last stays");
    press(&mut settings, "up up");
    assert_eq!(lit(&mut settings, &rows), Some("0"), "the first stays");
    press(&mut settings, "space");
    assert_eq!(font(&mut settings), "", "Space picks System");
    assert!(!shows(&mut settings, "0"), "and shuts it");
    assert_eq!(
        ringed(&mut settings, &["subtitle-font"]),
        Some("subtitle-font"),
        "the keys back on its button"
    );

    pick_family(&mut settings);
    press(&mut settings, "enter");
    assert!(shows(&mut settings, "0"), "Return opens it too");
    press(&mut settings, "down up enter");
    assert_eq!(font(&mut settings), "", "Return picks too");
    assert!(
        !shows(&mut settings, "0"),
        "and shuts it, not opened again as Return is let go"
    );

    pick_family(&mut settings);
    press(&mut settings, "space up escape");
    assert!(!shows(&mut settings, "0"), "Escape shuts it");
    assert_eq!(font(&mut settings), family, "picking nothing");
}

#[gpui::test]
fn each_font_the_menu_lists_is_the_setting_once_picked(cx: &mut TestAppContext) {
    let listed_first = cx.update(|cx| super::installed_fonts(cx));
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    settings.simulate_resize(size(px(720.), px(1800.)));
    click(&mut settings, "pane-Subtitles");
    // Listed as the menu first opens, once text is drawn.
    click(&mut settings, "subtitle-font");
    let listed = settings.update(|window, cx| {
        let view = window.root::<SettingsView>().flatten().unwrap();
        view.read(cx).font_menu.fonts.clone()
    });
    assert_eq!(*listed, *listed_first, "the same whenever asked");
    assert!(!listed.is_empty());
    press(&mut settings, "escape");
    for (ix, family) in listed.iter().enumerate() {
        click(&mut settings, "subtitle-font");
        click(&mut settings, (ix + 1).to_string().leak());
        let font = settings.update(|_, cx| cx.global::<Settings>().subtitles.font.clone());
        assert_eq!(font, family.as_ref(), "picked from {listed:?}");
    }
}

#[test]
fn of_the_fonts_gpui_falls_back_to_only_those_installed_are_listed() {
    let cx = TestAppContext::with_native_text();
    let listed = cx.update(|cx| super::installed_fonts(cx));
    let listed = |family: &str| listed.iter().any(|font| font == family);
    // gpui lists these whether they're installed or not.
    let fallbacks = [
        "Helvetica",
        "Segoe UI",
        "Ubuntu",
        "Adwaita Sans",
        "Cantarell",
        "Noto Sans",
        "DejaVu Sans",
        "Arial",
    ];
    for family in fallbacks {
        // As subtitles naming it find it.
        let installed = cx.update(|cx| cx.text_system().font_id(&gpui::font(family)).is_ok());
        assert_eq!(listed(family), installed, "{family}");
    }
    if cfg!(target_os = "macos") {
        assert!(listed("Helvetica"), "a Mac's own");
        assert!(!listed("Segoe UI"), "Windows' own");
    }
}
