//! The PIN window: as another Plays asks to pair with this one, to cast
//! here, the PIN to type on it, in a small window of its own in front.
//! Cancel, or closing the window, turns the pairing down. It closes as the
//! PIN is tried, or the Plays that asked goes.

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions, div,
};

use super::Receiving;
use crate::player_window::float_with_players;
use crate::screens;
use crate::ui::APP_ID;
use crate::ui::components::{Button, Icon};
use crate::ui::frame::{framed, title_bar};
use crate::ui::theme::Theme;
use crate::ui::theme::layout::TRAFFIC_LIGHTS;
use crate::ui::theme::pin::WINDOW_SIZE;
use crate::ui::theme::text::TextStyle;

pub struct PinView {
    pin: String,
}

impl PinView {
    /// Open the window showing `pin`, in front, on the screen in use
    /// (`screens::in_use`).
    pub fn open_window(pin: String, cx: &mut App) -> Option<WindowHandle<Self>> {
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
                    title: Some("Pair with Another Plays".into()),
                    appears_transparent: mac,
                    traffic_light_position: mac.then_some(TRAFFIC_LIGHTS),
                }),
                is_resizable: false,
                is_minimizable: false,
                app_id: Some(APP_ID.into()),
                focus: true,
                ..Default::default()
            },
            |window, cx| {
                // Closed by hand, it's turned down.
                window.on_window_should_close(cx, |_, cx| {
                    Receiving::refuse_pairing(cx);
                    true
                });
                cx.new(|_| Self { pin })
            },
        );
        match opened {
            Ok(handle) => {
                float_with_players(cx);
                Some(handle)
            }
            Err(err) => {
                log::error!("could not show the PIN: {err:#}");
                None
            }
        }
    }

    /// The PIN it shows.
    #[cfg(test)]
    pub fn pin(&self) -> &str {
        &self.pin
    }
}

impl Render for PinView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let bar =
            title_bar(None, false, window).map(|bar| bar.absolute().top_0().left_0().right_0());
        let pin = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .px_6()
            .bg(theme.background)
            .text_color(theme.text)
            .font_family(theme.font.clone())
            .child(Icon::new("cast").color(theme.accent))
            .child(div().text_title().child("Pair with Another Plays"))
            .child(
                div()
                    .text_sm()
                    .text_center()
                    .text_color(theme.text_muted)
                    .child("Another Plays asks to cast here. Type this PIN on it."),
            )
            .child(
                div()
                    .debug_selector(|| "receiving-pin".into())
                    .text_display()
                    .child(self.pin.clone()),
            )
            .child(
                div()
                    .pt_2()
                    .child(Button::new("receiving-pin-cancel", "Cancel").on_click(
                        |_, window, cx| {
                            Receiving::refuse_pairing(cx);
                            window.remove_window();
                        },
                    )),
            )
            .children(bar);
        framed(pin, false, window, &theme)
    }
}

#[cfg(test)]
#[path = "tests/pin_view.rs"]
mod tests;
