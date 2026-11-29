//! Going on to the next file at the end of this one, as playing it to its
//! end does (`PlayerView::play_on`): over a video's last seconds, a
//! countdown to it, a ring around the seconds left that empties as they
//! go, beside a button that plays it now. The ring, hovered, is a cross
//! that calls going on off for this file, as a command does, leaving the
//! button to play it by hand.

use std::f32::consts::TAU;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Div, MouseButton, Path, PathBuilder, Pixels, Stateful, canvas, div,
    point, px,
};

use super::PlayerView;
use super::osd::note_button;
use crate::settings::Settings;
use crate::ui::components::{Button, ComponentSize, Icon, Panel};
use crate::ui::theme::player::{CONTROLS_INSET, UP_NEXT_RING_WIDTH, UP_NEXT_SECONDS};
use crate::ui::theme::{controls, overlay, panel};

/// How long before its end a video counts down to the next file.
pub const COUNTDOWN: f64 = 15.;
/// How long a video is, at the least, for it to count down: a shorter one
/// would count down most of the way through.
pub const LEAST: f64 = 60.;

/// What a video shows over its last seconds, with a next file to go on to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UpNext {
    /// The countdown to it, with this many seconds left.
    Counting(f64),
    /// Going on to it called off: a button to play it by hand.
    CalledOff,
}

/// What a video of `duration`, at `position`, shows as it nears its end,
/// with a next file to go on to: the countdown, or, once going on is
/// called off (`stays`), the button, through its end. None for one of
/// `LEAST` or less, or before its last `COUNTDOWN` seconds.
pub fn up_next(position: f64, duration: f64, stays: bool) -> Option<UpNext> {
    let left = duration - position;
    if duration <= LEAST || left > COUNTDOWN {
        None
    } else if stays {
        Some(UpNext::CalledOff)
    } else {
        (left > 0.).then_some(UpNext::Counting(left))
    }
}

/// The seconds the countdown shows with `left`: whole, rounded up, so it
/// starts at `COUNTDOWN` and ends at 1.
pub fn seconds(left: f64) -> u32 {
    left.ceil() as u32
}

/// How much of the way round its ring is with `left`: all of it at the
/// start of the countdown, none at its end.
pub fn ring(left: f64) -> f32 {
    (left / COUNTDOWN).clamp(0., 1.) as f32
}

/// The line `part` of the way round a ring in `bounds`, clockwise from its
/// top, its middle `UP_NEXT_RING_WIDTH` in from their edges; none for none
/// of the way.
pub fn arc(bounds: Bounds<Pixels>, part: f32) -> Option<Path<Pixels>> {
    if part <= 0. {
        return None;
    }
    let radius = (bounds.size.width.min(bounds.size.height) - UP_NEXT_RING_WIDTH) / 2.;
    let center = bounds.center();
    let at = |turn: f32| {
        let angle = turn * TAU;
        point(
            center.x + radius * angle.sin(),
            center.y - radius * angle.cos(),
        )
    };
    let radii = point(radius, radius);
    let mut path = PathBuilder::stroke(UP_NEXT_RING_WIDTH);
    path.move_to(at(0.));
    if part >= 1. {
        // An arc can't end where it starts: all the way round is two.
        path.arc_to(radii, px(0.), false, true, at(0.5));
        path.arc_to(radii, px(0.), false, true, at(0.));
    } else {
        path.arc_to(radii, px(0.), part > 0.5, true, at(part));
    }
    path.build().ok()
}

impl PlayerView {
    /// Whether playing to its end goes on to another file: the next in its
    /// playlist, if it has one, else, as Settings say, its next episode in
    /// its folder (`play_on`).
    pub(super) fn goes_on(&self, cx: &App) -> bool {
        match &self.playlist {
            Some(playlist) => playlist.beside(1).is_some(),
            None => cx.global::<Settings>().play_next_episode && self.next_episode().is_some(),
        }
    }

    /// Whether going on to the next file at its end is called off, for this
    /// file.
    pub fn stays(&self) -> bool {
        self.stays
    }

    /// What it shows over its last seconds, if it's a video going on to
    /// another file (`goes_on`), as `up_next` says.
    pub fn up_next_now(&self, cx: &App) -> Option<UpNext> {
        let has_video = self
            .playback
            .local()
            .info()
            .is_some_and(|info| info.has_video);
        if !has_video || !self.goes_on(cx) {
            return None;
        }
        up_next(self.position(), self.duration()?, self.stays)
    }

    /// Stop at the end of this file rather than go on to the next, or say
    /// nothing goes on.
    pub fn stay(&mut self, cx: &mut Context<Self>) {
        if self.goes_on(cx) {
            self.stays = true;
            cx.notify();
        } else {
            self.note("Nothing plays next", cx);
        }
    }

    /// The countdown, or the button left once it's called off, low on the
    /// right above the controls, where skipping's is, which it shows in
    /// place of. Presses on it don't reach the picture under it.
    pub(super) fn render_up_next(&self, cx: &mut Context<Self>) -> Option<Div> {
        let up_next = self.up_next_now(cx)?;
        let countdown = match up_next {
            UpNext::Counting(left) => Some(render_countdown(left, cx)),
            UpNext::CalledOff => None,
        };
        let button = note_button(Button::new("up-next", "Next Episode").ghost())
            .on_click(cx.listener(|this, _, _, cx| this.open_next_episode(cx)));
        Some(
            div()
                .absolute()
                .right(CONTROLS_INSET)
                .bottom(self.subtitle_clearance() + CONTROLS_INSET)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    Panel::note(
                        div()
                            .flex()
                            .items_center()
                            // As far apart as buttons are, so their
                            // hovered backgrounds don't touch.
                            .gap_2()
                            .children(countdown)
                            .child(button),
                    )
                    .id("up-next-note")
                    // As far in on its ends as above and below.
                    .px(panel::NOTE_PADDING_Y),
                ),
        )
    }
}

/// The ring counting down with `left`, the seconds in it; hovered, a cross
/// that calls going on off.
fn render_countdown(left: f64, cx: &mut Context<PlayerView>) -> Stateful<Div> {
    const GROUP: &str = "up-next-countdown";
    let part = ring(left);
    let size = ComponentSize::Small.pick(controls::HEIGHT);
    let shown_on_hover = |shown: bool| {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .map(|this| if shown { this.invisible() } else { this })
            .group_hover(GROUP, move |style| {
                if shown {
                    style.visible()
                } else {
                    style.invisible()
                }
            })
    };
    div()
        .id("up-next-countdown")
        .debug_selector(|| "up-next-countdown".into())
        .group(GROUP)
        .relative()
        .flex_none()
        .size(size)
        .rounded_full()
        .cursor_pointer()
        .hover(|style| style.bg(overlay::hover()))
        .on_click(cx.listener(|this, _, _, cx| this.stay(cx)))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| {
                    for (part, color) in [(1., overlay::track()), (part, overlay::text())] {
                        if let Some(arc) = arc(bounds, part) {
                            window.paint_path(arc, color);
                        }
                    }
                },
            )
            .size_full(),
        )
        .child(
            shown_on_hover(false)
                .text_size(UP_NEXT_SECONDS)
                .text_color(overlay::text())
                .child(seconds(left).to_string()),
        )
        .child(
            shown_on_hover(true).child(
                Icon::new("close")
                    .size(UP_NEXT_SECONDS)
                    .color(overlay::text())
                    .debug_selector("up-next-stay"),
            ),
        )
}

#[cfg(test)]
#[path = "tests/up_next.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/up_next_properties.rs"]
mod properties;
