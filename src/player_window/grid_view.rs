//! The grid of blocks, as they were arranged, or in rows as Settings say,
//! or the maximized block alone, each drawn by a `BlockView` of its own. A
//! block dragged by its picture near the edge of another, in its window or
//! another, goes on that side of it, and onto its middle, in its place.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, AnyView, App, Bounds, Context, Div, DragMoveEvent, Entity, EntityId, Hsla,
    MouseButton, MouseUpEvent, Pixels, Point, StyleRefinement, Subscription, Window, canvas, div,
    px, relative,
};
use serde_json::{Value, json};

use super::arrangement::{Axis, Node, Side};
use super::{PlayerWindowHandle, PlayerWindowView};
use crate::app::front_to_back;
use crate::block::{Block, BlockLayout, BlockView, BlockViewEvent, DraggedBlock};
use crate::ui::theme::layout::BLOCK_GAP;

/// What draws the window's blocks.
#[derive(Default)]
pub(super) struct GridView {
    /// In the order the window has its blocks, then any it has let go of
    /// but not yet said so (`PlayerWindowEvent::LetGo`).
    pub(super) slots: Vec<Slot>,
    /// Where each block shown is in the window, as last drawn: what a
    /// block dragged over it is dropped on.
    cells: Cells,
    /// Where a block dragged over the window, from it or another, goes
    /// now; none with none over it.
    pub(super) dropping: Option<Dropping>,
    /// The other window a block dragged from this one is over, which shows
    /// where it goes.
    over: Option<PlayerWindowHandle>,
}

/// Where each block shown is in a window, as last drawn.
type Cells = Rc<RefCell<Vec<(EntityId, Bounds<Pixels>)>>>;

/// Where a block dragged over a window goes, let go there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Dropping {
    /// Into the window, empty, last, as files dropped there go.
    Into,
    /// On `side` of the block `onto`; with none, in its place.
    Beside { onto: EntityId, side: Option<Side> },
}

/// A block in the window, and what draws it here.
pub(super) struct Slot {
    pub(super) block: Entity<Block>,
    pub(super) view: Entity<BlockView>,
    _subscription: Subscription,
}

impl GridView {
    /// What draws `block`, once it has a view.
    fn view_of(&self, block: &Entity<Block>) -> Option<Entity<BlockView>> {
        self.slots
            .iter()
            .find(|slot| slot.block == *block)
            .map(|slot| slot.view.clone())
    }
}

/// A block's view as the grid draws it: cached, drawn again only once it
/// changes (`notify`), it's moved or resized, or the whole window is
/// (`refresh`), not each time another block plays a frame.
fn cached(view: Entity<BlockView>) -> AnyView {
    AnyView::from(view).cached(StyleRefinement::default().size_full())
}

impl PlayerWindowView {
    /// The window's blocks changed, or where they are, or the mouse: each
    /// is drawn by a view of its own, told where it is and whether the
    /// mouse is in the window. The one in the top-left corner is under the
    /// traffic lights.
    pub(super) fn blocks_changed(&mut self, cx: &mut Context<Self>) {
        let player_window = self.player_window.read(cx);
        let blocks = player_window.blocks().to_vec();
        let maximized = player_window.maximized();
        let active = player_window.active_block().map(|block| block.entity_id());
        let keyboard_focus = player_window.keyboard_focus();
        let opened = player_window.opened();
        let video_only = player_window.video_only();
        let mut old = std::mem::take(&mut self.grid.slots);
        for block in blocks {
            let slot = match old.iter().position(|slot| slot.block == block) {
                Some(at) => old.remove(at),
                None => self.slot(block, cx),
            };
            self.grid.slots.push(slot);
        }
        let shown = self.grid.slots.len();
        self.grid.slots.extend(old);

        let alone = shown == 1;
        let top_left = maximized.or_else(|| self.grid.slots.first().map(|s| s.block.entity_id()));
        // A ring tells which block the keys went to, among others, but for
        // video only.
        let ring = keyboard_focus && maximized.is_none() && !alone && !video_only;
        for slot in &self.grid.slots[..shown] {
            let id = Some(slot.block.entity_id());
            let layout = BlockLayout {
                active: active == id,
                focus_ring: ring && active == id,
                opened,
                maximized: maximized == id,
                alone,
                top_left: top_left == id,
                mouse_in_window: self.mouse.inside,
                mouse_idle: self.mouse.idle,
                resizing: self.mouse.resizing,
                video_only,
            };
            slot.view.update(cx, |view, cx| view.set_layout(layout, cx));
        }
        cx.notify();
    }

    /// `block`, drawn here from now on.
    fn slot(&self, block: Entity<Block>, cx: &mut Context<Self>) -> Slot {
        let (graveyard, window) = (self.graveyard.clone(), self.window);
        let view = cx.new(|cx| BlockView::new(block.clone(), graveyard, window, cx));
        let id = block.entity_id();
        let subscription = cx.subscribe(&view, move |this, _, event, cx| match event {
            BlockViewEvent::Activate => {
                this.player_window
                    .update(cx, |player_window, cx| player_window.activate(id, cx));
            }
            BlockViewEvent::Pressed => {
                this.player_window
                    .update(cx, |player_window, _| player_window.note_front_block(id));
            }
            BlockViewEvent::PictureClicked { to_front: true } => this.mouse_moved(cx),
            BlockViewEvent::PictureClicked { to_front: false } => this.picture_clicked(cx),
            // Whether the window lets what's behind it show changes.
            BlockViewEvent::SeeThrough => cx.notify(),
            // For the menus, which hear it themselves.
            BlockViewEvent::Changed => {}
        });
        Slot {
            block,
            view,
            _subscription: subscription,
        }
    }

    /// The window let go of `block`: closed (`closed`), so what it drew
    /// goes with it, or moved to another window, which draws it from now
    /// on.
    pub(super) fn let_go(&mut self, block: &Entity<Block>, closed: bool, cx: &mut Context<Self>) {
        let Some(at) = self.grid.slots.iter().position(|slot| slot.block == *block) else {
            return;
        };
        let slot = self.grid.slots.remove(at);
        slot.view.update(cx, |view, cx| {
            if closed {
                view.release_pictures(cx);
            } else {
                view.moved_away(cx);
            }
        });
    }

    pub(super) fn render_grid(&self, drop_highlight: Hsla, cx: &Context<Self>) -> impl IntoElement {
        let player_window = self.player_window.read(cx);
        let blocks = player_window.blocks();
        let maximized = player_window
            .maximized()
            .filter(|&id| blocks.iter().any(|block| block.entity_id() == id));
        let layout = match maximized {
            Some(id) => Some(Node::Block(id)),
            None => player_window.arrangement(cx),
        };
        self.grid.cells.borrow_mut().clear();
        let drawing = Drawing {
            blocks,
            droppable: maximized.is_none() && blocks.len() > 1,
            dropping: self.grid.dropping,
            drop_highlight,
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<DraggedBlock>, window, cx| {
                    let dragged = event.drag(cx).0;
                    this.drag_moved(dragged, event.event.position, window, cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    this.drag_ended(event.position, window, cx);
                }),
            )
            .children(layout.map(|node| self.render_node(&node, 1., Axis::Column, &drawing, cx)))
    }

    /// `node`, its `share` of the room along `along`, the way the split it's
    /// in goes: a block's cell, room left, or cells split side by side or
    /// one over another.
    fn render_node(
        &self,
        node: &Node,
        share: f32,
        along: Axis,
        drawing: &Drawing,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut part = div().min_w_0().min_h_0().flex_basis(px(0.));
        part.style().flex_grow = Some(share);
        let part = match along {
            Axis::Row => part.h_full(),
            Axis::Column => part.w_full(),
        };
        match node {
            Node::Block(id) => self.render_cell(part, *id, drawing, cx),
            Node::Gap => part.into_any_element(),
            Node::Split(axis, parts) => part
                .flex()
                .when(*axis == Axis::Column, |split| split.flex_col())
                .gap(BLOCK_GAP)
                .children(
                    (parts.iter())
                        .map(|part| self.render_node(&part.node, part.share, *axis, drawing, cx)),
                )
                .into_any_element(),
        }
    }

    /// The block `id`'s cell, `part`: what draws it, measured as it's laid
    /// out, and, while another's dragged over it, where that one goes,
    /// lit.
    fn render_cell(
        &self,
        part: Div,
        id: EntityId,
        drawing: &Drawing,
        cx: &Context<Self>,
    ) -> AnyElement {
        let lit = match drawing.dropping {
            Some(Dropping::Beside { onto, side }) if onto == id => Some(side),
            _ => None,
        };
        let cells = self.grid.cells.clone();
        let view = (drawing.blocks.iter())
            .find(|block| block.entity_id() == id)
            .and_then(|block| self.grid.view_of(block));
        // Tests find a block by where it is in the window's list: "block-0"
        // first. Only test builds look for where that is.
        let selector = || {
            let index = (drawing.blocks.iter()).position(|block| block.entity_id() == id);
            format!("block-{}", index.unwrap_or_default())
        };
        part.debug_selector(selector)
            .relative()
            .children(view.map(cached))
            .child(
                canvas(
                    move |bounds, _, _| cells.borrow_mut().push((id, bounds)),
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .when_some(lit, |cell, side| {
                cell.child(drop_zone(side, drawing.drop_highlight))
            })
            // Over the block, what takes a block dropped on it.
            .when(drawing.droppable, |cell| {
                cell.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .on_drop(cx.listener(|this, dragged: &DraggedBlock, window, cx| {
                            let dropping = this.dropping_at(dragged.0, window.mouse_position(), cx);
                            this.show_dropping(None, cx);
                            this.drop_block(dragged.0, dropping, cx);
                        })),
                )
            })
            .into_any_element()
    }

    /// Where the block `dragged` goes, let go at `at` in this window: on
    /// the side of the block there that it's near, or in its place; into
    /// the window, empty. Nowhere over itself, room left or the toolbar.
    pub(super) fn dropping_at(
        &self,
        dragged: EntityId,
        at: Point<Pixels>,
        cx: &App,
    ) -> Option<Dropping> {
        if self.player_window.read(cx).blocks().is_empty() {
            return Some(Dropping::Into);
        }
        let cells = self.grid.cells.borrow();
        let &(onto, bounds) = cells.iter().find(|(_, bounds)| bounds.contains(&at))?;
        (onto != dragged).then(|| Dropping::Beside {
            onto,
            side: Side::at(at, bounds),
        })
    }

    /// Show where a block dragged over the window goes: `dropping`; none
    /// once it's gone.
    pub(super) fn show_dropping(&mut self, dropping: Option<Dropping>, cx: &mut Context<Self>) {
        if self.grid.dropping != dropping {
            self.grid.dropping = dropping;
            cx.notify();
        }
    }

    /// The block `dragged` from here was moved to `at`: over this window,
    /// where it goes shows here; over another player window, there.
    fn drag_moved(
        &mut self,
        dragged: EntityId,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let inside = Bounds::new(Point::default(), window.viewport_size()).contains(&at);
        let screen = window.bounds().origin + at;
        let there = (!inside)
            .then(|| other_window_at(screen, window, cx))
            .flatten();
        let here = inside.then(|| self.dropping_at(dragged, at, cx)).flatten();
        self.show_dropping(here, cx);
        let was = std::mem::replace(&mut self.grid.over, there);
        if let Some(was) = was.filter(|&was| Some(was) != there) {
            was.update_view(cx, |view, _, cx| view.show_dropping(None, cx))
                .ok();
        }
        if let Some(there) = there {
            there
                .update_view(cx, |view, window, cx| {
                    let dropping = view.dropping_at(dragged, screen - window.bounds().origin, cx);
                    view.show_dropping(dropping, cx);
                })
                .ok();
        }
    }

    /// The mouse was let go at `at`, off the grid: a block dragged from
    /// here over another player window goes where it shows it would; out
    /// of this one, over none, into a window of its own there.
    fn drag_ended(&mut self, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        self.show_dropping(None, cx);
        let dragged = window
            .active_drag_value::<DraggedBlock>(cx)
            .map(|dragged| dragged.0);
        let screen = window.bounds().origin + at;
        let Some(there) = self.grid.over.take() else {
            let out = !Bounds::new(Point::default(), window.viewport_size()).contains(&at);
            if let Some(dragged) = dragged.filter(|_| out) {
                move_to_new_window(dragged, screen, window, cx);
            }
            return;
        };
        let dropped = there.update_view(cx, |view, window, cx| {
            let dropping = dragged
                .and_then(|dragged| view.dropping_at(dragged, screen - window.bounds().origin, cx));
            view.show_dropping(None, cx);
            dropping.and_then(|dropping| view.drop_command(dropping, cx))
        });
        if let (Some(dragged), Ok(Some((command, args)))) = (dragged, dropped) {
            self.player_window.update(cx, |player_window, cx| {
                player_window.send_to_block(dragged, command, args, cx);
            });
        }
    }

    /// The command that puts a block dropped here `dropping` where it
    /// goes, and what it's given: beside the block it's on, or in its
    /// place, in whichever window it's from; last, into an empty window.
    fn drop_command(&self, dropping: Dropping, cx: &App) -> Option<(&'static str, Value)> {
        let player_window = self.player_window.read(cx);
        let (onto, side) = match dropping {
            Dropping::Into => {
                let window = player_window.id().to_string();
                return Some(("block.move_to_window", json!({ "window": window })));
            }
            Dropping::Beside { onto, side } => (onto, side),
        };
        let block = (player_window.blocks().iter()).find(|block| block.entity_id() == onto)?;
        let name = block.read(cx).id().to_string();
        Some(match side {
            Some(side) => (
                "block.place",
                json!({ "beside": name, "side": side.name() }),
            ),
            None => ("block.swap", json!({ "with": name })),
        })
    }

    /// Put the block `id`, dropped here, `dropping`.
    fn drop_block(&self, id: EntityId, dropping: Option<Dropping>, cx: &mut App) {
        let Some((command, args)) = dropping.and_then(|dropping| self.drop_command(dropping, cx))
        else {
            return;
        };
        self.player_window.update(cx, |player_window, cx| {
            player_window.send_to_block(id, command, args, cx);
        });
    }
}

/// What a grid is drawn with.
struct Drawing<'a> {
    blocks: &'a [Entity<Block>],
    /// It has several blocks showing, which a block's dropped on.
    droppable: bool,
    dropping: Option<Dropping>,
    drop_highlight: Hsla,
}

/// Where a block dropped `side` of a cell goes in it, lit: its half on
/// that side, or all of it, in its place.
fn drop_zone(side: Option<Side>, color: Hsla) -> Div {
    let zone = div()
        .debug_selector(|| "drop-zone".into())
        .absolute()
        .bg(color);
    match side {
        Some(Side::Left) => zone.top_0().left_0().h_full().w(relative(0.5)),
        Some(Side::Right) => zone.top_0().right_0().h_full().w(relative(0.5)),
        Some(Side::Above) => zone.top_0().left_0().w_full().h(relative(0.5)),
        Some(Side::Below) => zone.bottom_0().left_0().w_full().h(relative(0.5)),
        None => zone.top_0().left_0().size_full(),
    }
}

/// Move the block `dragged` from `window` into a window of its own,
/// centered on `at`, a point on its screen, once the mouse is up, as a
/// block's moved where it's dropped.
fn move_to_new_window(dragged: EntityId, at: Point<Pixels>, window: &Window, cx: &mut App) {
    let Some(from) = PlayerWindowHandle::of(window.window_handle()) else {
        return;
    };
    cx.defer(move |cx| {
        let moved = from.update(cx, |player_window, window, cx| {
            player_window.move_to_new_window_at(dragged, at, window, cx)
        });
        if let Ok(Err(err)) = moved {
            log::warn!("can't open a window: {err:#}");
        }
    });
}

/// The player window frontmost at `at`, a point on the screen `window` is
/// on, but `window`. None on another screen: where each window is, is
/// where it is on its own.
fn other_window_at(at: Point<Pixels>, window: &Window, cx: &mut App) -> Option<PlayerWindowHandle> {
    let own = window.window_handle();
    let screen = window.display(cx).map(|display| display.id());
    front_to_back(cx)
        .into_iter()
        .filter(|&other| other != own)
        .filter_map(PlayerWindowHandle::of)
        .find(|other| {
            other
                .update_view(cx, |_, other, cx| {
                    let there = other.display(cx).map(|display| display.id());
                    there == screen && other.bounds().contains(&at)
                })
                .unwrap_or(false)
        })
}

#[cfg(test)]
#[path = "tests/grid_view.rs"]
mod tests;
