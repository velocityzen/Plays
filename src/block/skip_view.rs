//! The view of the Skip button, which shows at the lower right above the
//! controls (`State::skip`).
//!
//! In the last seconds before the next file, a countdown shows beside the
//! button. It is a ring around the seconds that are left, and it empties with
//! time. When the pointer is over the ring, it becomes a cross. A click on the
//! cross cancels the next file, as Stay on This File does. The button does the
//! same as the command `block.playback.skip`.

use std::f32::consts::TAU;

use gpui::prelude::*;
use gpui::{
    Bounds, Context, Div, MouseButton, Path, PathBuilder, Pixels, Stateful, canvas, div, point, px,
};
use serde_json::Value;

use super::block::Block;
use super::block_view::BlockView;
use super::osd_view::note_button;
use super::skip::{Skip, ring, seconds};
use ui::components::{Button, ComponentSize, Icon, Panel};
use ui::theme::player::{COUNTDOWN_RING_WIDTH, COUNTDOWN_SECONDS};
use ui::theme::{Theme, controls, panel};

impl BlockView {
    /// Skip's button, as `skip` is, with the countdown before it while it
    /// counts down, `overlays` as far in as all over the video is. Presses
    /// on it don't reach the picture under it.
    pub(super) fn render_skip(
        &self,
        block: &Block,
        skip: Skip,
        overlays: f32,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> Div {
        let countdown = match skip {
            Skip::Next {
                countdown: Some(left),
            } => Some(render_countdown(left, theme, cx)),
            _ => None,
        };
        let button = note_button(Button::new("skip", skip.label()).ghost()).on_click(
            cx.listener(|this, _, _, cx| this.send("block.playback.skip", Value::Null, cx)),
        );
        div()
            .absolute()
            .right(panel::INSET)
            .bottom(self.clearance(block, cx) + panel::INSET)
            .opacity(overlays)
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
fn render_countdown(left: f64, theme: &Theme, cx: &Context<BlockView>) -> Stateful<Div> {
    const GROUP: &str = "skip-countdown";
    let (hover, track, text) = (theme.hover, theme.track, theme.text);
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
        .hover(move |style| style.bg(hover))
        .on_click(cx.listener(|this, _, _, cx| {
            this.send("block.playback.stay", Value::Null, cx);
        }))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| {
                    for (part, color) in [(1., track), (part, text)] {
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
                .child(seconds(left).to_string()),
        )
        .child(
            shown_on_hover(true).child(
                Icon::new("close")
                    .size(COUNTDOWN_SECONDS)
                    .color(text)
                    .debug_selector("skip-stay"),
            ),
        )
}

/// Returns the line of a ring in `bounds`, clockwise from the top.
///
/// `part` is the part of the full circle, from 0 to 1. The middle of the line
/// is `COUNTDOWN_RING_WIDTH` inside the edges. Returns `None` if there is
/// nothing to draw.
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
#[path = "tests/skip_view.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/skip_view_samples.rs"]
mod samples;
