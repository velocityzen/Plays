//! Skip's button, low on the right above the controls, as `State::skip`
//! says: its label, a note's button, just its label until hovered, on a
//! note of its own, as an update ready's Dismiss is; and over a video's
//! last seconds as it goes on to the next file, the countdown to it beside
//! it, a ring around the seconds left that empties as they go. The ring,
//! hovered, is a cross that calls going on off for this file, as Stay on
//! This File does. Pressing the button skips as `block.playback.skip` does.

use std::f32::consts::TAU;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Div, MouseButton, Path, PathBuilder, Pixels, Stateful, canvas, div,
    point, px,
};

use super::{After, Skip, State, ring, seconds};
use crate::settings::Settings;
use crate::ui::components::{Button, ComponentSize, Icon, Panel};
use crate::ui::player::PlayerView;
use crate::ui::player::osd::note_button;
use crate::ui::theme::player::{CONTROLS_INSET, COUNTDOWN_RING_WIDTH, COUNTDOWN_SECONDS};
use crate::ui::theme::{controls, overlay, panel};

impl PlayerView {
    /// What comes after its file: the next in its playlist, if it has one,
    /// else its next episode in its folder (`next_episode`).
    fn after(&self, cx: &App) -> After {
        match &self.playlist {
            Some(playlist) => After::in_playlist(playlist.beside(1).is_some()),
            None => After::in_folder(
                self.next_episode().is_some(),
                cx.global::<Settings>().play_next_episode,
            ),
        }
    }

    /// Where it is and what comes after it: all Skip decides from.
    pub fn skip_state(&self, cx: &App) -> State {
        State {
            chapters: self.chapters(),
            position: self.position(),
            duration: self.duration(),
            video: self
                .playback
                .local()
                .info()
                .is_some_and(|info| info.has_video),
            after: self.after(cx),
            stays: self.stays,
        }
    }

    /// What Skip shows now, and pressing it does, if anything, as
    /// `State::skip` says.
    pub fn skip_now(&self, cx: &App) -> Option<Skip> {
        self.skip_state(cx).skip()
    }

    /// Skip as `skip_now` says, or say there's nothing to.
    pub fn skip(&mut self, cx: &mut Context<Self>) {
        match self.skip_now(cx) {
            Some(Skip::Past(_, to)) => {
                self.seek(to);
                cx.notify();
            }
            Some(Skip::Next { .. }) => self.open_next_episode(cx),
            None => self.note("Nothing to skip", cx),
        }
    }

    /// Play the next episode, as `after` finds it.
    pub(in crate::ui::player) fn open_next_episode(&mut self, cx: &mut Context<Self>) {
        if self.playlist.is_some() {
            self.open_neighbor(1, cx);
        } else if let Some(next) = self.next_episode().map(ToOwned::to_owned) {
            self.play_instead(next, cx);
        }
    }

    /// Whether going on to the next file at its end is called off, for this
    /// file.
    pub fn stays(&self) -> bool {
        self.stays
    }

    /// Stop at the end of this file rather than go on to the next, or say
    /// nothing goes on.
    pub fn stay(&mut self, cx: &mut Context<Self>) {
        if self.skip_state(cx).goes_on() {
            self.stays = true;
            cx.notify();
        } else {
            self.note("Nothing plays next", cx);
        }
    }

    /// Skip's button, as `skip` is, with the countdown before it while it
    /// counts down. Presses on it don't reach the picture under it.
    pub(in crate::ui::player) fn render_skip(&self, skip: Skip, cx: &mut Context<Self>) -> Div {
        let countdown = match skip {
            Skip::Next {
                countdown: Some(left),
            } => Some(render_countdown(left, cx)),
            _ => None,
        };
        let button = note_button(Button::new("skip", skip.label()).ghost())
            .on_click(cx.listener(|this, _, _, cx| this.skip(cx)));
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
                .id("skip-note")
                // As far in on its ends as above and below.
                .px(panel::NOTE_PADDING_Y),
            )
    }
}

/// The ring counting down with `left`, the seconds in it; hovered, a cross
/// that calls going on off.
fn render_countdown(left: f64, cx: &mut Context<PlayerView>) -> Stateful<Div> {
    const GROUP: &str = "skip-countdown";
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
        .id("skip-countdown")
        .debug_selector(|| "skip-countdown".into())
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
                .text_size(COUNTDOWN_SECONDS)
                .text_color(overlay::text())
                .child(seconds(left).to_string()),
        )
        .child(
            shown_on_hover(true).child(
                Icon::new("close")
                    .size(COUNTDOWN_SECONDS)
                    .color(overlay::text())
                    .debug_selector("skip-stay"),
            ),
        )
}

/// The line `part` of the way round a ring in `bounds`, clockwise from its
/// top, its middle `COUNTDOWN_RING_WIDTH` in from their edges; none for
/// none of the way.
pub fn arc(bounds: Bounds<Pixels>, part: f32) -> Option<Path<Pixels>> {
    if part <= 0. {
        return None;
    }
    let radius = (bounds.size.width.min(bounds.size.height) - COUNTDOWN_RING_WIDTH) / 2.;
    let center = bounds.center();
    let at = |turn: f32| {
        let angle = turn * TAU;
        point(
            center.x + radius * angle.sin(),
            center.y - radius * angle.cos(),
        )
    };
    let radii = point(radius, radius);
    let mut path = PathBuilder::stroke(COUNTDOWN_RING_WIDTH);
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

#[cfg(test)]
#[path = "tests/button.rs"]
mod tests;
