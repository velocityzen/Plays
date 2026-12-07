//! The grid of blocks, in rows as Settings says, or the maximized block alone,
//! each drawn by a `BlockView` of its own. A block dragged by its picture onto
//! another takes its place.

use gpui::prelude::*;
use gpui::{AnyView, App, Context, Entity, EntityId, Hsla, StyleRefinement, Subscription, div};
use serde_json::json;

use super::PlayerWindowView;
use super::blocks::columns;
use crate::block::{Block, BlockLayout, BlockView, BlockViewEvent, DraggedBlock};
use crate::ui::theme::layout::BLOCK_GAP;

/// What draws the window's blocks.
#[derive(Default)]
pub(super) struct GridView {
    /// In the order the window has its blocks, then any it has let go of
    /// but not yet said so (`PlayerWindowEvent::LetGo`).
    pub(super) slots: Vec<Slot>,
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
        let blocks = player_window.blocks.clone();
        let maximized = player_window.maximized;
        let active = player_window.active_block().map(|block| block.entity_id());
        let keyboard_focus = player_window.keyboard_focus;
        let video_only = player_window.video_only;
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
            BlockViewEvent::PictureClicked => this.mouse_rests(cx),
            // Whether the window lets what's behind it show changes.
            BlockViewEvent::SeeThrough => cx.notify(),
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
        let blocks = &player_window.blocks;
        let maximized = player_window
            .maximized
            .and_then(|id| blocks.iter().find(|block| block.entity_id() == id));
        let visible: Vec<&Entity<Block>> = match maximized {
            Some(block) => vec![block],
            None => blocks.iter().collect(),
        };
        let columns = columns(visible.len(), cx);
        let reorder = visible.len() > 1;

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(BLOCK_GAP)
            .children(visible.chunks(columns).map(|row| {
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(BLOCK_GAP)
                    .children(row.iter().map(|block| {
                        // Tests find a block by where it is in the window's
                        // list: "block-0" first.
                        let id = block.entity_id();
                        let index = blocks.iter().position(|other| other.entity_id() == id);
                        div()
                            .debug_selector(move || format!("block-{}", index.unwrap_or_default()))
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .children(self.grid.view_of(block).map(cached))
                            // Over the block, where another dragged onto it
                            // goes.
                            .when(reorder, |cell| {
                                cell.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .size_full()
                                        .drag_over::<DraggedBlock>(move |style, dragged, _, _| {
                                            if dragged.0 == id {
                                                style
                                            } else {
                                                style.bg(drop_highlight)
                                            }
                                        })
                                        .on_drop(cx.listener(
                                            move |this, dragged: &DraggedBlock, _, cx| {
                                                this.drop_block(dragged.0, id, cx);
                                            },
                                        )),
                                )
                            })
                    }))
                    .children((row.len()..columns).map(|_| div().flex_1().min_w_0()))
            }))
    }

    /// Move the block `id`, dropped on the block `onto`, to its place.
    fn drop_block(&self, id: EntityId, onto: EntityId, cx: &mut App) {
        self.player_window.update(cx, |player_window, cx| {
            let place = player_window
                .blocks
                .iter()
                .position(|block| block.entity_id() == onto);
            if let Some(place) = place
                && id != onto
            {
                player_window.send_to_block(id, "block.move", json!({"position": place + 1}), cx);
            }
        });
    }
}

#[cfg(test)]
#[path = "tests/grid_view.rs"]
mod tests;
