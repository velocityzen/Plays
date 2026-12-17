//! Generic presentation: components, the theme, the text field,
//! Markdown, the window's frame and its buttons, and the debug gallery.
//! The app's features draw with it; it names none of them, and is told
//! what it needs as values, such as how the app looks (`theme::Look`).

pub mod components;
#[cfg(test)]
#[path = "tests/desktop_file.rs"]
mod desktop_file;
pub mod double_click;
pub mod fade;
pub mod focus;
pub mod frame;
#[cfg(debug_assertions)]
pub mod gallery;
#[cfg(test)]
#[path = "tests/generic.rs"]
mod generic;
#[cfg(test)]
#[path = "tests/gpui_shaders.rs"]
mod gpui_shaders;
pub mod markdown;
pub mod sentence;
mod system_colors;
pub mod text_input;
pub mod theme;
pub mod traffic_lights;

/// The time the UI goes by, as its fades, notes and waits do.
pub fn now(cx: &gpui::App) -> std::time::Instant {
    Hooked::now(cx)
}

/// The hooks the UI calls: none, but in a test.
#[cfg(not(test))]
type Hooked = crate::hooks::Unhooked;
#[cfg(test)]
use hooks::Hooked;

impl Hooks for crate::hooks::Unhooked {}

/// The time a test has the UI go by.
trait Hooks {
    /// The UI's time: the system's clock, as the app runs.
    fn now(_cx: &gpui::App) -> std::time::Instant {
        std::time::Instant::now()
    }
}

#[cfg(test)]
#[path = "tests/mod_hooks.rs"]
mod hooks;

#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;

/// The windows' app_id on Wayland and WM_CLASS on X11, by which Linux
/// finds their desktop file, `resources/linux/plays.desktop`, and its icon.
pub const APP_ID: &str = "plays";
