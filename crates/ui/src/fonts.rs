//! The fonts installed: what a font setting can name, the subtitles' in
//! Plays' Settings window, palette and API, and what the UI's font is
//! picked from.

use gpui::{App, SharedString};

/// The font families installed, sorted, for a font setting's choices. It
/// leaves out the system's hidden fonts, and the fonts gpui falls back to
/// on other systems, which it lists whether they are installed or not.
pub fn installed_fonts(cx: &App) -> Vec<SharedString> {
    const FALLBACKS: &[&str] = &[
        "Helvetica",
        "Segoe UI",
        "Ubuntu",
        "Adwaita Sans",
        "Cantarell",
        "Noto Sans",
        "DejaVu Sans",
        "Arial",
    ];
    let text_system = cx.text_system();
    let mut names: Vec<String> = text_system
        .all_font_names()
        .into_iter()
        .filter(|name| !name.starts_with('.'))
        // Found by its own name, as subtitles find the font they name.
        .filter(|name| {
            !FALLBACKS.contains(&name.as_str())
                || text_system.font_id(&gpui::font(name.clone())).is_ok()
        })
        .collect();
    names.sort_by_cached_key(|name| name.to_lowercase());
    names.dedup();
    names.into_iter().map(SharedString::from).collect()
}

#[cfg(test)]
#[path = "tests/fonts.rs"]
mod tests;
