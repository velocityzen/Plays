//! The settings file's row and menu, by keyboard.

use gpui::TestAppContext;

use super::Item;
use crate::settings::Settings;
use crate::testing::{self, lit, open_settings, press, ringed, shows, tab_to};

#[gpui::test]
fn keys_open_the_settings_files_menu_and_go_through_it(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let has_file = settings.update(|_, cx| Settings::path(cx).is_some());
    let rows: Vec<&'static str> = super::items(has_file)
        .into_iter()
        .map(|item: Item| item.id())
        .collect();
    tab_to(&mut settings, "settings-file");
    press(&mut settings, "space");
    assert!(shows(&mut settings, rows[0]), "Space opens it");
    press(&mut settings, "up");
    assert_eq!(
        lit(&mut settings, &rows),
        rows.last().copied(),
        "↑: its last"
    );
    press(&mut settings, "escape");
    assert!(!shows(&mut settings, rows[0]), "Escape shuts it");
    assert_eq!(
        ringed(&mut settings, &["settings-file"]),
        Some("settings-file"),
        "the keys back on its row"
    );
}
