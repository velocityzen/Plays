//! The installed fonts.

use gpui::{App, SharedString};

/// Returns the names of the installed font families, in alphabetical order.
///
/// The list does not contain the hidden fonts of the system. It also does not
/// contain fallback fonts that gpui reports but that are not installed.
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
