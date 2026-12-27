use std::time::Instant;

use gpui::prelude::*;
use gpui::{App, Div, MouseButton, MouseDownEvent, Stateful, Window, black, div};

use super::Panel;
use crate as ui;
use crate::fade::{Fade, Fades};
use crate::theme::sheet;

/// The state of a modal sheet: whether it is open, and how far it has faded
/// in.
///
/// Store it in the view that draws the card, and draw the card with
/// [`draw`](Self::draw). The durations of the fades come from [`Fades::get`].
///
/// When the sheet closes, the window must take back the keyboard focus. It must
/// keep the view until [`is_gone`](Self::is_gone) returns `true`, so that the
/// sheet can fade out.
#[derive(Clone, Copy, Debug)]
pub struct Sheet(Fade);

impl Sheet {
    /// Creates an open sheet, which fades in.
    ///
    /// `before` is the sheet that this sheet replaces, if any. The new sheet
    /// then starts from its opacity.
    pub fn open(before: Option<Self>, cx: &App) -> Self {
        let mut fade = before.map_or_else(Fade::default, |before| before.0);
        fade.show(true, ui::now(cx), Fades::get(cx));
        Self(fade)
    }

    /// Returns `true` if the sheet is open. A sheet that fades out is not
    /// open.
    pub fn is_up(&self) -> bool {
        self.0.is_shown()
    }

    /// Returns `true` if the sheet is closed and completely faded out. The
    /// window can then drop its view.
    pub fn is_gone(&self, cx: &App) -> bool {
        !self.is_up() && !self.0.is_fading(ui::now(cx))
    }

    /// Closes the sheet, which then fades out.
    ///
    /// Returns `true` if the sheet was open. Use the result to handle the
    /// answer of the user only once, because a second click can arrive before
    /// the sheet is drawn again.
    pub fn close(&mut self, cx: &App) -> bool {
        let up = self.is_up();
        self.0.show(false, ui::now(cx), Fades::get(cx));
        up
    }

    /// How far in it is at `now`, from 0 (gone) to 1.
    fn at(&self, now: Instant) -> f32 {
        self.0.at(now)
    }

    /// Draws the sheet over the whole window.
    ///
    /// - `over` is the element that covers and darkens the window. Its padding
    ///   sets the position of the card.
    /// - `card` is the card, usually from [`Panel::sheet`].
    /// - `on_dismiss` is called when the user clicks outside the card.
    ///
    /// An open sheet blocks the mouse for the rest of the window. While it
    /// fades out, the card ignores clicks, and clicks around the card reach
    /// the window.
    pub fn draw(
        &self,
        over: Stateful<Div>,
        card: Panel,
        on_dismiss: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &App,
    ) -> Stateful<Div> {
        let now = ui::now(cx);
        if self.0.is_fading(now) {
            window.request_animation_frame();
        }
        let up = self.is_up();
        over.absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .justify_center()
            // Otherwise the card stretches to the bottom of the window.
            .items_start()
            .bg(black().opacity(sheet::BACKDROP))
            .opacity(self.at(now))
            .when(up, |this| {
                this.occlude().on_mouse_down(MouseButton::Left, on_dismiss)
            })
            .child(
                // It takes the mouse, so clicks inside it don't dismiss it.
                card.occlude().when(!up, |card| {
                    card.child(div().absolute().top_0().left_0().size_full().occlude())
                }),
            )
    }
}

#[cfg(test)]
#[path = "tests/sheet.rs"]
mod tests;
