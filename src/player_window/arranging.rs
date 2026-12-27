//! Arranges the blocks of a window by hand.
//!
//! The user can put a block beside another one, which splits the cell of that
//! one. The block can come from this window or from another one. The user can
//! also swap two blocks. The arrangement follows when blocks open or close.
//!
//! Until the user puts a block beside another one, the blocks are in rows,
//! with the number of columns from Settings. Blocks that float over the grid
//! are not part of the arrangement.

use gpui::{App, Context, Entity, EntityId, Pixels, Size};
use serde_json::Value;

use crate::block::Block;
use crate::player_window::arrangement::{Node, Side};
use crate::player_window::blocks::columns;
use crate::player_window::{PlayerWindow, PlayerWindowEvent};
use ui::theme::layout::WINDOW_SIZE;

impl PlayerWindow {
    /// How its blocks are laid out, but those that float: as arranged by
    /// hand, or in rows as Settings' columns say; none with none.
    pub(in crate::player_window) fn arrangement(&self, cx: &App) -> Option<Node> {
        self.arrangement_of(&self.grid_ids(), cx)
    }

    /// How its blocks are laid out, with `ids` those in the grid.
    pub(in crate::player_window) fn arrangement_of(
        &self,
        ids: &[EntityId],
        cx: &App,
    ) -> Option<Node> {
        match &self.arranged {
            Some(arranged) => Some(arranged.clone()),
            None => Node::grid(ids, columns(ids.len(), cx)),
        }
    }

    /// How its blocks were arranged by hand, as `window.inspect` and events
    /// tell it, each by its id; none while they're in rows.
    pub(in crate::player_window) fn arranged_told(&self, cx: &App) -> Option<Value> {
        let name = |id: EntityId| {
            let block = self.blocks.iter().find(|block| block.entity_id() == id)?;
            Some(block.read(cx).id().to_string())
        };
        self.arranged
            .as_ref()
            .map(|arranged| arranged.to_json(&name))
    }

    /// Its blocks as they're laid out now, arranged by hand from here on,
    /// the room left in the grid's last row going to those beside it.
    fn arranged_by_hand(&mut self, cx: &App) -> Option<Node> {
        match self.arranged.take() {
            Some(arranged) => Some(arranged),
            None => self.arrangement(cx).and_then(Node::without_gaps),
        }
    }

    /// The room it lays its blocks out in, as it was last drawn; a new
    /// window's before then.
    pub(in crate::player_window) fn room(&self) -> Size<Pixels> {
        if self.room.width > Pixels::ZERO && self.room.height > Pixels::ZERO {
            self.room
        } else {
            WINDOW_SIZE
        }
    }

    /// A block `id` added last: arranged by hand, it goes beside the last
    /// block, splitting its cell along its longer side.
    pub(in crate::player_window) fn arrange_added(&mut self, id: EntityId) {
        let Some(arranged) = self.arranged.take() else {
            return;
        };
        let last = arranged.blocks().last().copied();
        self.arranged = Some(match last {
            Some(last) => {
                let side = arranged.longer_side(last, self.room());
                arranged.with(id, last, side)
            }
            None => Node::Block(id),
        });
    }

    /// The block `id` gone: arranged by hand, the others take its room.
    pub(in crate::player_window) fn arrange_without(&mut self, id: EntityId) {
        self.arranged = self
            .arranged
            .take()
            .and_then(|arranged| arranged.without(id));
    }

    /// The blocks in the order they're arranged in, by hand, then those
    /// that float; with one block or none in the grid, there's nothing to
    /// arrange, and files opened next go in rows as Settings' columns say.
    pub(in crate::player_window) fn follow_arrangement(&mut self) {
        self.keep_one_in_grid();
        if self.blocks.len() - self.floating.len() <= 1 {
            self.arranged = None;
        }
        let order = self.arranged.as_ref().map(Node::blocks);
        let floating: Vec<EntityId> = self.floating.iter().map(|float| float.id).collect();
        self.blocks.sort_by_key(|block| {
            let id = block.entity_id();
            let place =
                (order.as_ref()).and_then(|order| order.iter().position(|&other| other == id));
            (floating.contains(&id), place)
        });
    }

    /// Puts the block `id` on the given side of the block `beside`, and splits
    /// the cell of that block.
    ///
    /// This is the same as dropping the block there. The block no longer
    /// floats, no block is maximized anymore, and shortcuts go to `id`.
    /// Nothing happens if `beside` floats, because it has no cell.
    pub fn place_block(
        &mut self,
        id: EntityId,
        beside: EntityId,
        side: Side,
        cx: &mut Context<Self>,
    ) {
        let there = self.place_of(id).is_some() && self.place_of(beside).is_some();
        if id == beside || !there || self.floats(beside) {
            return;
        }
        self.land(id);
        self.arranged = self
            .arranged_by_hand(cx)
            .and_then(|arranged| arranged.without(id))
            .map(|arranged| arranged.with(id, beside, side));
        self.maximized = None;
        self.active = Some(id);
        self.follow_arrangement();
        self.blocks_changed(cx);
    }

    /// Takes a block from another window, and puts it on the given side of the
    /// block `beside`.
    ///
    /// The block keeps its own audio output, or else uses the output of this
    /// window. The keys go to it, and no block is maximized anymore. If
    /// `beside` is not in the grid, the block goes to the end, as in
    /// [`take_block`](Self::take_block).
    pub fn take_block_beside(
        &mut self,
        block: Entity<Block>,
        beside: EntityId,
        side: Side,
        cx: &mut Context<Self>,
    ) {
        if self.place_of(beside).is_none() || self.floats(beside) {
            return self.take_block(block, cx);
        }
        let id = block.entity_id();
        self.arranged = self
            .arranged_by_hand(cx)
            .map(|arranged| arranged.with(id, beside, side));
        self.play_here(&block, cx);
        self.blocks.push(block);
        self.maximized = None;
        self.active = Some(id);
        self.note_front_block(id);
        self.follow_arrangement();
        self.blocks_changed(cx);
    }

    /// Swaps the blocks `a` and `b`. This is the same as dropping one on the
    /// middle of the other.
    ///
    /// If one of them floats, the other one floats after the swap. Shortcuts
    /// go to `a`.
    pub fn swap_blocks(&mut self, a: EntityId, b: EntityId, cx: &mut Context<Self>) {
        let (Some(from), Some(to)) = (self.place_of(a), self.place_of(b)) else {
            return;
        };
        if from == to {
            return;
        }
        self.blocks.swap(from, to);
        self.arranged = self.arranged.take().map(|arranged| arranged.swapped(a, b));
        self.swap_floating(a, b);
        self.active = Some(a);
        self.follow_arrangement();
        self.blocks_changed(cx);
    }

    /// Puts `incoming`, a block from another window, in the place of the block
    /// `out`.
    ///
    /// Returns the block `out`, which the caller can put in the place of
    /// `incoming` to swap blocks between windows. Returns `None` if `out` is
    /// not in this window. The keys go to `incoming` if `front` is `true`, or
    /// if they went to `out` before.
    pub fn exchange_block(
        &mut self,
        out: EntityId,
        incoming: Entity<Block>,
        front: bool,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Block>> {
        let at = self.place_of(out)?;
        let id = incoming.entity_id();
        self.play_here(&incoming, cx);
        let gone = std::mem::replace(&mut self.blocks[at], incoming);
        self.note_added_block(id);
        self.arranged = self
            .arranged
            .take()
            .map(|arranged| arranged.swapped(out, id));
        self.swap_floating(out, id);
        if self.maximized == Some(out) {
            self.maximized = Some(id);
        }
        if front || self.active == Some(out) {
            self.active = Some(id);
        }
        if front {
            self.note_front_block(id);
        }
        cx.emit(PlayerWindowEvent::LetGo {
            block: gone.clone(),
            closed: false,
        });
        self.blocks_changed(cx);
        Some(gone)
    }
}

#[cfg(test)]
#[path = "tests/arranging.rs"]
mod tests;
