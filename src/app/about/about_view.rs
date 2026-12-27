//! The About window.
//!
//! It shows the app icon, the name, the version, the build date, a link to the
//! repository, and the copyright. On macOS, the icon comes from the app bundle
//! if Plays runs from one (`about_view+macos.rs`). Otherwise the window draws
//! the icon itself.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Global, Image, TitlebarOptions, Window, WindowBounds, WindowHandle,
    WindowOptions, div, img, linear_color_stop, linear_gradient, rgb, svg,
};

use super::about::{REPOSITORY, copyright, release_date, version};
use crate::player_window::float_with_players;
use crate::screens;
use crate::settings::{IconColor, Settings};
use ui::APP_ID;
use ui::components::{Button, Sizable};
use ui::frame::{framed, title_bar};
use ui::theme::Theme;
use ui::theme::about::{ICON, ICON_GLYPH, ICON_GRADIENT, ICON_RADIUS, WINDOW_SIZE};
use ui::theme::layout::TRAFFIC_LIGHTS;
use ui::theme::text::TextStyle;

#[cfg(target_os = "macos")]
#[path = "about_view+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "about_view+linux.rs"]
mod os;

/// Creates a link that opens the repository in the browser.
///
/// `id` is the id of the element. The text is the URL without `https://`.
pub fn repository_link(id: &'static str) -> Button {
    let shown = REPOSITORY
        .trim_start_matches("https://")
        .trim_end_matches('/');
    Button::new(id, shown)
        .link()
        .small()
        .on_click(|_, _, cx| cx.open_url(REPOSITORY))
}

/// The content of the About window.
pub struct AboutView {
    /// The icon the app bundle has, when it runs from one.
    icon: Option<Arc<Image>>,
    /// The icon's color, as Settings have it.
    color: IconColor,
}

/// The About window, once it has been opened.
struct AboutWindow(WindowHandle<AboutView>);
impl Global for AboutWindow {}

impl AboutView {
    /// Brings the About window to the front.
    ///
    /// If the window is not open, it opens on the screen in use
    /// (`screens::in_use`).
    pub fn open_window(cx: &mut App) {
        if let Some(handle) = cx.try_global::<AboutWindow>().map(|open| open.0)
            && handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            return;
        }
        let mac = cfg!(target_os = "macos");
        let screen = screens::in_use(cx);
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    screen,
                    WINDOW_SIZE,
                    cx,
                ))),
                display_id: screen,
                titlebar: Some(TitlebarOptions {
                    title: Some("About Plays".into()),
                    appears_transparent: mac,
                    traffic_light_position: mac.then_some(TRAFFIC_LIGHTS),
                }),
                is_resizable: false,
                is_minimizable: false,
                app_id: Some(APP_ID.into()),
                focus: true,
                ..Default::default()
            },
            |_, cx| {
                cx.new(|cx| {
                    cx.observe_global::<Settings>(Self::settings_changed)
                        .detach();
                    Self {
                        icon: os::bundle_icon(),
                        color: cx.global::<Settings>().icon_color,
                    }
                })
            },
        );
        match opened {
            Ok(handle) => {
                cx.set_global(AboutWindow(handle));
                float_with_players(cx);
            }
            Err(err) => log::error!("could not open About: {err:#}"),
        }
    }
}

impl AboutView {
    /// The icon in the color just picked, if it changed.
    fn settings_changed(&mut self, cx: &mut Context<Self>) {
        let color = cx.global::<Settings>().icon_color;
        if color != self.color {
            self.color = color;
            self.icon = os::bundle_icon();
            cx.notify();
        }
    }
}

impl Render for AboutView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let icon = match &self.icon {
            Some(icon) => img(icon.clone()).size(ICON).into_any_element(),
            None => drawn_icon(self.color).into_any_element(),
        };
        let bar =
            title_bar(None, false, window).map(|bar| bar.absolute().top_0().left_0().right_0());
        let about = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_1()
            .bg(theme.background)
            .text_color(theme.text)
            .font_family(theme.font.clone())
            .child(icon)
            .child(div().pt_3().text_display().child("Plays"))
            .child(
                div()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child(version()),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child(release_date()),
            )
            .child(div().pt_3().child(repository_link("about-repository")))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(copyright()),
            )
            .children(bar);
        framed(about, false, window, &theme)
    }
}

/// The app icon as Icon Composer draws it, in `color`: its glyph on a
/// gradient, in a rounded square.
fn drawn_icon(color: IconColor) -> impl IntoElement {
    let (top, bottom) = color.gradient();
    div()
        .size(ICON)
        .flex()
        .items_center()
        .justify_center()
        .superellipse(ICON_RADIUS)
        .bg(linear_gradient(
            180.,
            linear_color_stop(rgb(top.0), 0.),
            linear_color_stop(rgb(bottom.0), ICON_GRADIENT),
        ))
        .child(
            svg()
                .path("icons/app-glyph.svg")
                .size(ICON * ICON_GLYPH)
                .text_color(rgb(color.glyph().0)),
        )
}

#[cfg(test)]
#[path = "tests/about_view.rs"]
mod tests;
