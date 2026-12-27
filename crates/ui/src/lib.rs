//! The user interface toolkit of Plays, built on the gpui framework.
//!
//! The crate contains what the windows of Plays and its tools share:
//! components, colors and measures, window frames, a text field, Markdown and
//! keyboard navigation. It does not depend on the code of an app.
//!
//! # Usage
//!
//! 1. When the app starts, set the global [`UiFont`](theme::UiFont) and call
//!    [`refresh_system_colors`](theme::refresh_system_colors). The theme needs
//!    the font.
//! 2. Call [`text_input::bind_keys`] if a window has a text field, and
//!    [`motion::follow_system`] to respect the reduced motion setting of the
//!    system.
//! 3. In the `render` method of a view, get the colors with
//!    [`Theme::get`](theme::Theme::get) and build the content from the
//!    [`components`].
//! 4. Put the content in [`frame::framed`], which draws the window frame on
//!    systems where the app must draw it.
//!
//! Icons are assets of the app with the path `icons/{name}.svg`, so an app
//! that shows icons must provide them.
//!
//! # Examples
//!
//! ```no_run
//! use gpui::prelude::*;
//! use gpui::{App, Application, Context, Window, WindowOptions, div};
//! use ui::components::Switch;
//! use ui::frame::framed;
//! use ui::theme::{Theme, UiFont, pick_ui_font, refresh_system_colors};
//!
//! struct Repeat {
//!     on: bool,
//! }
//!
//! impl Render for Repeat {
//!     fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
//!         let theme = Theme::get(window, cx);
//!         let switch = Switch::new("repeat", self.on).on_toggle(cx.listener(
//!             |this, on: &bool, _, cx| {
//!                 this.on = *on;
//!                 cx.notify();
//!             },
//!         ));
//!         let content = div()
//!             .size_full()
//!             .bg(theme.background)
//!             .text_color(theme.text)
//!             .font_family(theme.font.clone())
//!             .child("Repeat")
//!             .child(switch);
//!         framed(content, true, window, &theme)
//!     }
//! }
//!
//! /// Runs an app with one window.
//! fn run() {
//!     Application::new().run(|cx: &mut App| {
//!         cx.set_global(UiFont(pick_ui_font(cx)));
//!         refresh_system_colors(cx);
//!         let opened = cx.open_window(WindowOptions::default(), |_, cx| {
//!             cx.new(|_| Repeat { on: false })
//!         });
//!         if let Err(error) = opened {
//!             eprintln!("The window did not open: {error}");
//!         }
//!     });
//! }
//! ```

#[cfg(target_os = "macos")]
#[path = "appkit+macos.rs"]
pub mod appkit;
pub mod components;
pub mod double_click;
pub mod fade;
pub mod focus;
pub mod fonts;
pub mod frame;
#[cfg(debug_assertions)]
pub mod gallery;
pub mod markdown;
pub mod motion;
pub mod sentence;
mod system_colors;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod text_input;
pub mod theme;
pub mod traffic_lights;

/// Returns the current time for fades and other animations.
///
/// Use it instead of `Instant::now`, because tests replace this clock with one
/// that they control.
pub fn now(cx: &gpui::App) -> std::time::Instant {
    Hooked::now(cx)
}

/// The hooks the UI calls: none, but in a test.
#[cfg(not(any(test, feature = "testing")))]
type Hooked = test_hooks::Unhooked;
#[cfg(any(test, feature = "testing"))]
use hooks::Hooked;

impl Hooks for test_hooks::Unhooked {}

/// The time a test has the UI go by.
trait Hooks {
    /// The UI's time: the system's clock, as the app runs.
    fn now(_cx: &gpui::App) -> std::time::Instant {
        std::time::Instant::now()
    }
}

#[cfg(any(test, feature = "testing"))]
#[path = "tests/mod_hooks.rs"]
mod hooks;

#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;

/// The application id of the windows on Linux: the `app_id` on Wayland and the
/// `WM_CLASS` on X11.
///
/// The desktop uses it to find the file `resources/linux/plays.desktop` and
/// the icon of the app.
pub const APP_ID: &str = "plays";
