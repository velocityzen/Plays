//! The About window: the app's icon, name, version, the day it was built,
//! a link to its repository and its copyright, in a small window of its
//! own, as macOS apps have it.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Global, Image, TitlebarOptions, Window, WindowBounds, WindowHandle,
    WindowOptions, div, img, linear_color_stop, linear_gradient, rgb, svg, white,
};

use super::APP_ID;
use super::components::{Button, Sizable};
use super::displays;
use super::frame::framed;
use super::theme::Theme;
use super::theme::about::{ICON, ICON_BOTTOM, ICON_GLYPH, ICON_RADIUS, ICON_TOP, WINDOW_SIZE};
use super::theme::layout::TRAFFIC_LIGHTS;
use super::theme::text::TextStyle;
use super::title_bar::{Controls, title_bar};
use super::workspace::float_with_players;

#[cfg(target_os = "macos")]
#[path = "about+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "about+linux.rs"]
mod os;

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The app's license, as `LICENSE` has it.
pub const LICENSE: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/LICENSE"));

/// The app's repository, `Cargo.toml`'s.
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// "Version 0.1.0".
pub fn version() -> &'static str {
    concat!("Version ", env!("CARGO_PKG_VERSION"))
}

/// The day the app was built, as "18 November 2026".
pub fn release_date() -> String {
    spell_date(env!("PLAYS_BUILD_DATE"))
}

/// "© 2026 2dubs LLC", from the license's copyright line.
pub fn copyright() -> String {
    copyright_in(LICENSE).unwrap_or_default()
}

/// The copyright `license` says, as "© 2026 2dubs LLC".
fn copyright_in(license: &str) -> Option<String> {
    license.lines().find_map(|line| {
        let holder = line.trim().strip_prefix("Copyright (c) ")?;
        Some(format!("© {holder}"))
    })
}

/// The link to the app's repository, which opens it in the browser:
/// "github.com/velocityzen/Plays".
pub fn repository_link(id: &'static str) -> Button {
    let shown = REPOSITORY
        .trim_start_matches("https://")
        .trim_end_matches('/');
    Button::new(id, shown)
        .link()
        .small()
        .on_click(|_, _, cx| cx.open_url(REPOSITORY))
}

/// "2026-11-18" as "18 November 2026"; as it is if it isn't a date.
fn spell_date(date: &str) -> String {
    let mut parts = date.split('-').map(str::parse::<usize>);
    match (parts.next(), parts.next(), parts.next()) {
        (Some(Ok(year)), Some(Ok(month @ 1..=12)), Some(Ok(day))) => {
            format!("{day} {} {year}", MONTHS[month - 1])
        }
        _ => date.to_owned(),
    }
}

pub struct AboutView {
    /// The icon the app bundle has, when it runs from one.
    icon: Option<Arc<Image>>,
}

/// The About window, once it has been opened.
struct AboutWindow(WindowHandle<AboutView>);
impl Global for AboutWindow {}

impl AboutView {
    /// Bring the About window to the front, opening it if it isn't open,
    /// on the display in use (`displays::in_use`).
    pub fn open_window(cx: &mut App) {
        if let Some(handle) = cx.try_global::<AboutWindow>().map(|open| open.0)
            && handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            return;
        }
        let mac = cfg!(target_os = "macos");
        let display = displays::in_use(cx);
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    display,
                    WINDOW_SIZE,
                    cx,
                ))),
                display_id: display,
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
                cx.new(|_| Self {
                    icon: os::bundle_icon(),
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

impl Render for AboutView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let icon = match &self.icon {
            Some(icon) => img(icon.clone()).size(ICON).into_any_element(),
            None => drawn_icon().into_any_element(),
        };
        let bar = title_bar(None, Controls::CLOSE_ONLY, window, &theme)
            .map(|bar| bar.absolute().top_0().left_0().right_0());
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

/// The app icon as Icon Composer draws it: its glyph on a gradient, in a
/// rounded square.
fn drawn_icon() -> impl IntoElement {
    div()
        .size(ICON)
        .flex()
        .items_center()
        .justify_center()
        .superellipse(ICON_RADIUS)
        .bg(linear_gradient(
            180.,
            linear_color_stop(rgb(ICON_TOP), 0.),
            linear_color_stop(rgb(ICON_BOTTOM), 1.),
        ))
        .child(
            svg()
                .path("icons/app-glyph.svg")
                .size(ICON * ICON_GLYPH)
                .text_color(white()),
        )
}

#[cfg(test)]
#[path = "tests/about.rs"]
mod tests;
