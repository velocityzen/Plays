//! Dragging a block by its picture: onto another block in its window, to
//! take that one's place, or out of it, into a window of its own; or, one
//! that floats, about its window, by its header too; or, as the only block
//! there or maximized, the window with it, as its title bar does. Dragging
//! the window by a block's header, as by its title bar, from its buttons
//! too, or on macOS by the block's top without one. Not in full screen,
//! where the window stays put.

use std::cell::Cell;

use gpui::prelude::*;
use gpui::{
    Context, Div, EntityId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, SharedString, Stateful, Window, div,
};

use super::block::Block;
use super::block_view::{BlockView, Hooks as _};
use ui::components::Panel;
use ui::theme::layout::{DRAG_START, DRAG_TITLE_MAX_WIDTH, DRAG_TITLE_OFFSET, WINDOW_DRAG_HEIGHT};
use ui::theme::overlay;

/// A block being dragged: onto another's place, or about its window.
#[derive(Clone)]
pub struct DraggedBlock {
    pub block: EntityId,
    pressed: Cell<Point<Pixels>>,
}

impl DraggedBlock {
    /// How far across and down the block it was pressed.
    pub fn pressed(&self) -> Point<Pixels> {
        self.pressed.get()
    }
}

/// What follows the mouse while a block is dragged: its title, beside the
/// pointer.
struct DraggedTitle {
    title: SharedString,
    /// Where the picture was pressed: gpui draws a drag from there, as far
    /// from the mouse as the picture's corner was.
    pressed: Point<Pixels>,
    /// The block follows the mouse itself, but with ⌥ held.
    floating: bool,
}

impl Render for DraggedTitle {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        if self.floating && !window.modifiers().alt {
            return div();
        }
        // After the pointer, or before it where the window would cut it off.
        let after = window.mouse_position().x + DRAG_TITLE_OFFSET.x + DRAG_TITLE_MAX_WIDTH
            <= window.viewport_size().width;
        let left = if after {
            self.pressed.x + DRAG_TITLE_OFFSET.x
        } else {
            self.pressed.x - DRAG_TITLE_OFFSET.x - DRAG_TITLE_MAX_WIDTH
        };
        // A drag is laid out with no room: the row gives the title its
        // most, and a long one is cut short there.
        div().child(
            div()
                .absolute()
                .left(left)
                .top(self.pressed.y + DRAG_TITLE_OFFSET.y)
                .w(DRAG_TITLE_MAX_WIDTH)
                .flex()
                .when(!after, |row| row.justify_end())
                .child(
                    Panel::note(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(overlay::text())
                            .child(self.title.clone()),
                    )
                    .text_xs()
                    .min_w_0(),
                ),
        )
    }
}

impl BlockView {
    /// Let the picture, `surface`, drag the block onto another's place, or
    /// the window with no other block showing.
    pub(super) fn drag_by_picture(
        &self,
        surface: Stateful<Div>,
        block: &Block,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        if !self.layout.alone && !self.layout.maximized {
            return self.drag_block(surface, block);
        }
        if window.is_fullscreen() {
            return surface;
        }
        surface
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, _| {
                    this.window_press = Some(event.position);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| this.window_press = None),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, _| {
                if move_window_once_dragged(&mut this.window_press, event, window) {
                    this.hooks.moved_window();
                }
            }))
    }

    /// Let `part`, at its top left, drag the block.
    fn drag_block(&self, part: Stateful<Div>, block: &Block) -> Stateful<Div> {
        let title = block.title().clone();
        let floating = self.layout.floating;
        let dragged = DraggedBlock {
            block: self.block.entity_id(),
            pressed: Cell::default(),
        };
        part.on_drag(dragged, move |dragged, pressed, _, cx| {
            dragged.pressed.set(pressed);
            cx.new(|_| DraggedTitle {
                title: title.clone(),
                pressed,
                floating,
            })
        })
    }

    /// Let a press on its header, `header`, dragged, move the window, as
    /// one on a title bar does: in the window's top `WINDOW_DRAG_HEIGHT`,
    /// lower than the macOS title bar goes, or anywhere on it with no
    /// other block showing, as the picture does. A press on one of its
    /// buttons too, which then doesn't click. A press on the header is
    /// never the picture's under it, to drag or expand the block. One that
    /// floats is moved by it instead, wherever it is, but by its buttons.
    pub(super) fn drag_by_header(
        &self,
        header: Stateful<Div>,
        block: &Block,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        if self.layout.floating {
            return self
                .drag_block(header, block)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        }
        let moves = !window.is_fullscreen();
        let anywhere = self.layout.alone || self.layout.maximized;
        header
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let at = event.position;
                    this.window_press =
                        (moves && (anywhere || at.y <= WINDOW_DRAG_HEIGHT)).then_some(at);
                    cx.stop_propagation();
                }),
            )
            .when(moves, |header| {
                header
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _, _| this.window_press = None),
                    )
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, _| {
                        if move_window_once_dragged(&mut this.window_press, event, window) {
                            this.hooks.moved_window();
                        }
                    }))
            })
    }
}

impl BlockView {
    /// Over the top of the picture of a block among others while its
    /// header isn't drawn, as `header_drawn` says, on macOS: a press in
    /// the window's top `WINDOW_DRAG_HEIGHT`, dragged, moves the window, as
    /// the header's would, and as the system's title bar did there
    /// (`PlayerWindow::options`). A lower one is the picture's.
    pub(super) fn window_strip(
        &self,
        header_drawn: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let among_others = !self.layout.alone && !self.layout.maximized && !self.layout.floating;
        let shown = !header_drawn && among_others && !window.is_fullscreen();
        (cfg!(target_os = "macos") && shown).then(|| {
            div()
                .id("window-strip")
                .debug_selector(|| "window-strip".into())
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(WINDOW_DRAG_HEIGHT)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        if event.position.y <= WINDOW_DRAG_HEIGHT {
                            this.window_press = Some(event.position);
                            cx.stop_propagation();
                        }
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseUpEvent, _, _| this.window_press = None),
                )
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, _| {
                    if move_window_once_dragged(&mut this.window_press, event, window) {
                        this.hooks.moved_window();
                    }
                }))
        })
    }
}

/// With the left button pressed at `press`, and the mouse moved to where
/// `event` says, move the window once it has gone further than a click
/// would, as from its title bar; whether it did. The press is forgotten
/// then, as the system has the mouse until its button is up, or once the
/// button is up.
pub fn move_window_once_dragged(
    press: &mut Option<Point<Pixels>>,
    event: &MouseMoveEvent,
    window: &mut Window,
) -> bool {
    let Some(pressed) = *press else {
        return false;
    };
    if event.pressed_button != Some(MouseButton::Left) {
        *press = None;
        return false;
    }
    if (event.position - pressed).magnitude() <= f64::from(f32::from(DRAG_START)) {
        return false;
    }
    *press = None;
    window.start_window_move();
    true
}

#[cfg(test)]
#[path = "tests/drag_view.rs"]
mod tests;
