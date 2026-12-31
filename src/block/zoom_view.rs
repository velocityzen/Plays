//! Zoom into the picture of a block with a pinch on a touchpad, and move the
//! picture with the mouse.
//!
//! A pinch zooms at the pointer. While the picture is zoomed, a drag moves the
//! picture in its block. In 360° video, a drag turns the view. With ⌥ held, the drag moves the window or the block,
//! as it does without a zoom. A swipe with two fingers also moves the picture,
//! and a swipe with ⌘ held zooms (`swipe_view`).

use gpui::prelude::*;
use gpui::{
    Context, CursorStyle, DispatchPhase, HitboxBehavior, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PinchEvent, Pixels, Point, TouchPhase, canvas,
};

use super::block::Block;
use super::block_view::BlockView;
use super::swipe_view::Swipe;
use ui::theme::layout::DRAG_START;

/// The left button held on a zoomed picture.
#[derive(Clone, Copy)]
pub(super) enum Hold {
    /// Pressed there, which is still a click.
    Pressed(Point<Pixels>),
    /// The picture goes with the mouse, which was last there.
    Moves(Point<Pixels>),
}

impl BlockView {
    /// Go on with the pinch over the block as `event` says, or start one.
    fn on_pinch(&mut self, event: &PinchEvent, cx: &mut Context<Self>) {
        if !self.pinches() {
            self.end_swipe(cx);
            self.swipe = Some(Swipe::pinch());
        }
        self.block.update(cx, |block, cx| {
            block.zoom_by(1. + event.delta, event.position, cx)
        });
        if event.phase == TouchPhase::Ended {
            self.end_swipe(cx);
        }
    }

    /// Whether the mouse can take the picture along: `block` shows it, here,
    /// larger than it fits, or as a view into 360° video.
    pub(super) fn moves_picture(&self, block: &Block) -> bool {
        block.can_look_around() && block.can_zoom() && !self.in_picture_in_picture()
    }

    /// The mouse went to `at` with the button held on the picture.
    fn move_held(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let from = match self.hold {
            Some(Hold::Pressed(from))
                if (at - from).magnitude() <= f64::from(f32::from(DRAG_START)) =>
            {
                return;
            }
            Some(Hold::Pressed(from) | Hold::Moves(from)) => from,
            None => return,
        };
        self.hold = Some(Hold::Moves(at));
        self.block
            .update(cx, |block, cx| block.move_picture(at - from, cx));
        cx.notify();
    }
}

/// Has the view hear of pinches over its block, which it fills, under all
/// that the block draws, and its block hear where that is. A pinch that
/// starts over it is its until it ends, wherever the mouse is then.
pub(super) fn watch_pinches(block: &Block, cx: &Context<BlockView>) -> impl IntoElement {
    let view = cx.entity().downgrade();
    let drawn_in = block.drawn_in().clone();
    canvas(
        move |bounds, window, _| {
            drawn_in.set(bounds);
            window.insert_hitbox(bounds, HitboxBehavior::Normal)
        },
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |event: &PinchEvent, phase, window, cx| {
                view.update(cx, |view, cx| match phase {
                    DispatchPhase::Capture if view.pinches() => {
                        view.on_pinch(event, cx);
                        cx.stop_propagation();
                    }
                    DispatchPhase::Bubble
                        if event.phase != TouchPhase::Ended
                            && hitbox.should_handle_scroll(window)
                            && view.block.read(cx).can_zoom() =>
                    {
                        view.on_pinch(event, cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                })
                .ok();
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Over a zoomed picture, under the rest: a drag moves the picture, and a
/// press let go where it was is a click on the picture. With ⌥, both go to
/// what is under it, which drags the window or the block.
pub(super) fn hold_picture(hold: Option<Hold>, cx: &Context<BlockView>) -> impl IntoElement {
    let view = cx.entity().downgrade();
    let moves = matches!(hold, Some(Hold::Moves(_)));
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            if moves {
                window.set_window_cursor_style(CursorStyle::ClosedHand);
            }
            window.on_mouse_event({
                let view = view.clone();
                move |event: &MouseDownEvent, phase, window, cx| {
                    let takes = phase == DispatchPhase::Bubble
                        && event.button == MouseButton::Left
                        && !event.modifiers.alt
                        && hitbox.is_hovered(window);
                    if takes {
                        view.update(cx, |view, _| {
                            view.hold = Some(Hold::Pressed(event.position));
                        })
                        .ok();
                        cx.stop_propagation();
                    }
                }
            });
            window.on_mouse_event({
                let view = view.clone();
                move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    view.update(cx, |view, cx| {
                        if event.dragging() {
                            view.move_held(event.position, cx);
                        } else if view.hold.take().is_some() {
                            cx.notify();
                        }
                    })
                    .ok();
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                    return;
                }
                view.update(cx, |view, cx| {
                    let held = view.hold.take();
                    if let Some(Hold::Pressed(_)) = held {
                        view.picture_clicked(event.click_count, cx);
                    }
                    if held.is_some() {
                        cx.notify();
                    }
                })
                .ok();
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

#[cfg(test)]
#[path = "tests/zoom_view.rs"]
mod tests;
