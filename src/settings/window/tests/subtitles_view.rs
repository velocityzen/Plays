//! The Subtitles pane.

use gpui::{TestAppContext, px, size};

use crate::testing::{self, click, open_settings, shows};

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
