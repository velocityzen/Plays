//! Draws the blocks that float over the grid.
//!
//! Each block is at the position in its [`Frame`], above the blocks that are
//! lower. The user drags a block by its picture or its header to move it, and
//! by an edge or a corner to resize it. The window gets the new frame when the
//! user releases the mouse. If the user holds ⌥, the block drops into the grid
//! like any other block (`grid_view`).

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, BoxShadow, Context, Div, DragMoveEvent, Empty,
    EntityId, ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
    ResizeEdge, Stateful, Window, black, canvas, div, point, px, size,
};

use super::PlayerWindowView;
use super::float::{Float, Frame};
use super::floating::shape;
use super::grid_view::Drawing;
use crate::block::DraggedBlock;
use ui::frame::{handle_cursor, handle_selector};
use ui::theme::float::{CORNER, EDGE, SHADOW_BLUR, SHADOW_OFFSET, SHADOW_OPACITY};
use ui::theme::layout::{TRAFFIC_LIGHTS_WIDTH, WINDOW_DRAG_HEIGHT};
use ui::theme::overlay;

/// The mouse's hold on a floating block.
#[derive(Default)]
pub(super) struct Hold {
    /// Which it moves or resizes, and where it is meanwhile, for as long as
    /// it's dragged.
    held: Option<(EntityId, Frame)>,
    /// Where the mouse was as it last pressed the edge of one.
    pressed: Point<Pixels>,
    /// Where the blocks are in the window, as last drawn, all together.
    area: Rc<Cell<Bounds<Pixels>>>,
}

/// An edge or a corner of the floating block `block`, dragged to resize it.
pub(super) struct DraggedEdge {
    block: EntityId,
    edge: ResizeEdge,
}

/// Every edge and corner, the corners over the edges.
const EDGES: [ResizeEdge; 8] = [
    ResizeEdge::Top,
    ResizeEdge::Right,
    ResizeEdge::Bottom,
    ResizeEdge::Left,
    ResizeEdge::TopLeft,
    ResizeEdge::TopRight,
    ResizeEdge::BottomRight,
    ResizeEdge::BottomLeft,
];

impl PlayerWindowView {
    /// The blocks that float, over the grid, each laid out once the grid
    /// is: where one goes takes how big the grid and the block both are.
    pub(super) fn render_floating(
        &self,
        drawing: &Drawing,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let player_window = self.player_window.read(cx);
        let floating: Vec<(Frame, f32, AnyElement)> = (player_window.floating().iter())
            .filter_map(|float| {
                let shape = shape(player_window.block(float.id)?.read(cx));
                let block = self.render_float(float.id, drawing, player_window.video_only(), cx);
                Some((self.frame_now(float, cx), shape, block))
            })
            .collect();
        let area = self.grid.hold.area.clone();
        let view = cx.entity().downgrade();
        canvas(
            move |bounds, window, cx| {
                area.set(bounds);
                (floating.into_iter())
                    .map(|(frame, shape, mut block)| {
                        let at = whole(frame.bounds(shape, bounds.size));
                        let room = size(
                            AvailableSpace::Definite(at.size.width),
                            AvailableSpace::Definite(at.size.height),
                        );
                        block.prepaint_as_root(bounds.origin + at.origin, room, window, cx);
                        block
                    })
                    .collect::<Vec<_>>()
            },
            move |_, blocks, window, cx| {
                for mut block in blocks {
                    block.paint(window, cx);
                }
                // Wherever it's let go, in or out of the window.
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() && event.button == MouseButton::Left {
                        view.update(cx, |this, cx| this.let_go_of_held(cx)).ok();
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// The floating block `id`: the mouse over it is over nothing below,
    /// and its edges resize it. A line and a shadow round it tell it from
    /// what's below, unless the window shows `video_only`.
    fn render_float(
        &self,
        id: EntityId,
        drawing: &Drawing,
        video_only: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let cell = div()
            .size_full()
            .occlude()
            .when(!video_only, |cell| cell.shadow(vec![shadow()]));
        self.render_cell(cell, id, drawing, cx)
            .id(("floating", id))
            .when(!video_only, |cell| {
                cell.child(
                    div()
                        .absolute()
                        .inset_0()
                        .border_1()
                        .border_color(overlay::outline()),
                )
            })
            .children(EDGES.map(|edge| Self::render_edge(id, edge, cx)))
            .into_any_element()
    }

    /// The `edge` of the floating block `block`, which dragged resizes it. A
    /// press on it is never its picture's under it.
    fn render_edge(block: EntityId, edge: ResizeEdge, cx: &Context<Self>) -> Stateful<Div> {
        let handle = div()
            .id(handle_selector(edge))
            .debug_selector(move || format!("float-{}", handle_selector(edge)))
            .absolute()
            .cursor(handle_cursor(edge))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.grid.hold.pressed = event.position;
                    cx.stop_propagation();
                }),
            )
            .on_drag(DraggedEdge { block, edge }, |_, _, _, cx| cx.new(|_| Empty));
        match edge {
            ResizeEdge::Top => handle.top_0().left_0().w_full().h(EDGE),
            ResizeEdge::Bottom => handle.bottom_0().left_0().w_full().h(EDGE),
            ResizeEdge::Left => handle.top_0().left_0().h_full().w(EDGE),
            ResizeEdge::Right => handle.top_0().right_0().h_full().w(EDGE),
            ResizeEdge::TopLeft => handle.top_0().left_0().size(CORNER),
            ResizeEdge::TopRight => handle.top_0().right_0().size(CORNER),
            ResizeEdge::BottomRight => handle.bottom_0().right_0().size(CORNER),
            ResizeEdge::BottomLeft => handle.bottom_0().left_0().size(CORNER),
        }
    }

    /// Where `float` is now: where the mouse has it, while it's dragged.
    fn frame_now(&self, float: &Float, cx: &App) -> Frame {
        (self.grid.hold.held)
            .filter(|&(held, _)| held == float.id && cx.has_active_drag())
            .map_or(float.frame, |(_, frame)| frame)
    }

    /// The floating block whose header is under the window's traffic
    /// lights: the highest there.
    pub(super) fn floating_top_left(&self, cx: &App) -> Option<EntityId> {
        let player_window = self.player_window.read(cx);
        let room = player_window.room();
        let under = |float: &&Float| {
            let Some(block) = player_window.block(float.id) else {
                return false;
            };
            let at = self
                .frame_now(float, cx)
                .bounds(shape(block.read(cx)), room);
            at.left() < TRAFFIC_LIGHTS_WIDTH && at.top() < WINDOW_DRAG_HEIGHT
        };
        (player_window.floating().iter().rev())
            .find(under)
            .map(|float| float.id)
    }

    /// Whether the block `dragged` moves about the window as it's dragged
    /// over it, floating here, but with ⌥ held (`alt`).
    pub(super) fn moves(&self, dragged: EntityId, alt: bool, cx: &App) -> bool {
        !alt && self.player_window.read(cx).floats(dragged)
    }

    /// Have the floating block `dragged` follow the mouse to `at`, held
    /// where it was pressed, as far as the window goes.
    pub(super) fn move_held(
        &mut self,
        dragged: &DraggedBlock,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let area = self.grid.hold.area.get();
        let to = at - dragged.pressed() - area.origin;
        self.hold(dragged.block, cx, |frame, shape| {
            frame.moved_to(to, shape, area.size)
        });
    }

    /// Resize the floating block whose edge is dragged as far as the mouse
    /// has gone since it pressed there.
    pub(super) fn edge_moved(
        &mut self,
        event: &DragMoveEvent<DraggedEdge>,
        cx: &mut Context<Self>,
    ) {
        let &DraggedEdge { block, edge } = event.drag(cx);
        let by = event.event.position - self.grid.hold.pressed;
        let area = self.grid.hold.area.get();
        self.hold(block, cx, |frame, shape| {
            frame.resized(edge, by, shape, area.size)
        });
    }

    /// Have the floating block `id` be where `to` puts it from where it
    /// was as the mouse took hold of it, given its shape.
    fn hold(&mut self, id: EntityId, cx: &mut Context<Self>, to: impl FnOnce(Frame, f32) -> Frame) {
        let player_window = self.player_window.read(cx);
        let held = (player_window.float_frame(id))
            .zip(player_window.block(id))
            .map(|(frame, block)| (id, to(frame, shape(block.read(cx)))));
        if self.grid.hold.held != held {
            self.grid.hold.held = held;
            self.blocks_changed(cx);
        }
    }

    /// Have the floating block the mouse moved go back where it was.
    pub(super) fn put_held_back(&mut self, cx: &mut Context<Self>) {
        if self.grid.hold.held.take().is_some() {
            self.blocks_changed(cx);
        }
    }

    /// The mouse was let go: the floating block it moved or resized stays
    /// where it has it. Moved out of the window, it goes elsewhere from
    /// there (`drag_ended`).
    fn let_go_of_held(&mut self, cx: &mut Context<Self>) {
        let Some((id, frame)) = self.grid.hold.held.take() else {
            return;
        };
        if cx.has_active_drag() {
            self.player_window.update(cx, |player_window, cx| {
                player_window.put_float(id, frame, cx);
            });
        }
        self.blocks_changed(cx);
    }

    /// ⌥ was pressed or let go while a block's dragged: it's shown where it
    /// goes now, as if the mouse had moved.
    pub(super) fn drag_modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dragged) = window.active_drag_value::<DraggedBlock>(cx).cloned() else {
            return;
        };
        let at = window.mouse_position();
        self.drag_moved(&dragged, at, event.modifiers.alt, window, cx);
        // Its title shows or goes.
        window.refresh();
    }
}

/// `bounds` with its sides on whole points, for its lines to be sharp.
fn whole(bounds: Bounds<Pixels>) -> Bounds<Pixels> {
    let corner = |at: Point<Pixels>| point(at.x.round(), at.y.round());
    Bounds::from_corners(corner(bounds.origin), corner(bounds.bottom_right()))
}

/// Round a block that floats, over those below.
fn shadow() -> BoxShadow {
    BoxShadow {
        color: black().opacity(SHADOW_OPACITY),
        offset: SHADOW_OFFSET,
        blur_radius: SHADOW_BLUR,
        spread_radius: px(0.),
    }
}

#[cfg(test)]
#[path = "tests/floating_view.rs"]
mod tests;
