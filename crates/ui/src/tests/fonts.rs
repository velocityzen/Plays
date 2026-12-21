use gpui::TestAppContext;

use super::*;

#[test]
fn of_the_fonts_gpui_falls_back_to_only_those_installed_are_listed() {
    let cx = TestAppContext::with_native_text();
    let listed = cx.update(|cx| installed_fonts(cx));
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
