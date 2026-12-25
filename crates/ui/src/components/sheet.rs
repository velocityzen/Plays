use std::time::Instant;

use gpui::prelude::*;
use gpui::{App, Div, MouseButton, MouseDownEvent, Stateful, Window, black, div};

use super::Panel;
use crate as ui;
use crate::fade::{Fade, Fades};
use crate::theme::dialog;

/// A modal sheet over a window, for the view that says what's on its card
/// to keep and draw with: whether it's up, and how far in it is, as it
/// fades in as it opens, and out once it's done with, as the app's `Fades`
/// say. Its window takes the keys back as it's done with, and keeps the
/// view till the sheet is `gone`.
#[derive(Clone, Copy, Debug)]
pub struct Sheet(Fade);

impl Sheet {
    /// Up, fading in, from as far in as the sheet it takes the place of
    /// is, if there's one there, up or on its way out.
    pub fn open(before: Option<Self>, cx: &App) -> Self {
        let mut fade = before.map_or_else(Fade::default, |before| before.0);
        fade.show(true, ui::now(cx), Fades::get(cx));
        Self(fade)
    }

    /// Whether it's up: not done with yet.
    pub fn is_up(&self) -> bool {
        self.0.shown()
    }

    /// Whether it's done with and all the way out, with nothing to draw.
    pub fn gone(&self, cx: &App) -> bool {
        !self.is_up() && !self.0.fading(ui::now(cx))
    }

    /// Done with: fade out. Whether it was up, as a sheet is done with
    /// once, and a second click can come before it's drawn again.
    pub fn close(&mut self, cx: &App) -> bool {
        let up = self.is_up();
        self.0.show(false, ui::now(cx), Fades::get(cx));
        up
    }

    /// How far in it is at `now`, from 0 (gone) to 1.
    fn at(&self, now: Instant) -> f32 {
        self.0.at(now)
    }

    /// `over`, with its padding, over all of its window, which it darkens,
    /// and `card` at its top, both as far in as this is. It takes the
    /// mouse, and a click around the card is `on_dismiss`'s. On its way
    /// out, the card is covered, so it takes nothing, and clicks around it
    /// reach what's under it.
    pub fn draw(
        &self,
        over: Stateful<Div>,
        card: Panel,
        on_dismiss: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &App,
    ) -> Stateful<Div> {
        let now = ui::now(cx);
        if self.0.fading(now) {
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
            .bg(black().opacity(dialog::BACKDROP))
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
