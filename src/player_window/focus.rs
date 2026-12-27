//! Moves the focus between blocks, and moves blocks in the grid, with the
//! keyboard.
//!
//! The focus goes to the block beside, above or below the current one. It can
//! also go to the previous or the next block in the order of the window.
//! Blocks that float come after the blocks in the grid. A floating block moves
//! around the window instead of in the grid.
//!
//! A block that gets the focus from the keyboard shows a ring until the mouse
//! moves. The block under the mouse then gets the focus. If Settings give the
//! focus only to a clicked block, the ring stays until a click.

use gpui::{App, Context, EntityId};

use crate::api;
use crate::player_window::PlayerWindow;
use crate::player_window::blocks::columns;
use crate::settings::{BlockFocus, Settings};

/// Whether the block the mouse goes over comes in front, as Settings say,
/// where it's the one clicked that does.
pub(in crate::player_window) fn mouse_brings_blocks(cx: &App) -> bool {
    cx.global::<Settings>().block_focus == BlockFocus::UnderMouse
}

/// The direction from the block in front to another block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toward {
    Left,
    Right,
    Up,
    Down,
    Previous,
    Next,
}

impl PlayerWindow {
    /// Brings the block in the direction `toward` to the front. If a block is
    /// maximized, the new one is maximized instead.
    pub fn focus_block(&mut self, toward: Toward, cx: &mut Context<Self>) {
        if let Some(to) = self.step(toward, cx) {
            let id = self.blocks[to].entity_id();
            self.bring_block(id, cx);
        }
    }

    /// Brings the block with this number to the front. Returns `false` if
    /// there are fewer blocks.
    ///
    /// Numbers count from 1 in reading order: row by row from the top, and
    /// each row from the left. Floating blocks come last. If a block is
    /// maximized, the new one is maximized instead.
    pub fn focus_block_number(&mut self, number: usize, cx: &mut Context<Self>) -> bool {
        let read = self.reading_order(cx);
        let Some(&id) = number.checked_sub(1).and_then(|at| read.get(at)) else {
            return false;
        };
        self.bring_block(id, cx);
        true
    }

    /// The blocks as they're read: row by row from the top, each row from
    /// the left; in rows as Settings' columns lay them out, their order.
    /// Then those that float.
    pub(in crate::player_window) fn reading_order(&self, cx: &App) -> Vec<EntityId> {
        let blocks = self.block_ids();
        let Some(arranged) = &self.arranged else {
            return blocks;
        };
        let mut read = self.fitted(arranged.clone(), cx).reading_order(self.room());
        read.extend(blocks.into_iter().filter(|&id| self.floats(id)));
        read
    }

    /// Brings the block that was in front before the current one to the front.
    /// A second call returns to the current one.
    ///
    /// Only blocks that the user clicked or selected with the keyboard count.
    pub fn recent_block(&mut self, cx: &mut Context<Self>) {
        let blocks = self.block_ids();
        let front = self.active_block().map(|block| block.entity_id());
        if let Some(id) = self.block_history.recent(front, |id| blocks.contains(&id)) {
            self.bring_block(id, cx);
        }
    }

    /// Goes back through the blocks that were in front.
    ///
    /// The first call brings the previous block to the front. If no other
    /// command runs in between, each further call goes back one more. It skips
    /// the blocks that it has already visited.
    pub fn back_block(&mut self, cx: &mut Context<Self>) {
        let blocks = self.block_ids();
        let front = self.active_block().map(|block| block.entity_id());
        let walking = api::previous_command(cx) == Some("block.back");
        if let Some(id) = self
            .block_history
            .back(front, walking, |id| blocks.contains(&id))
        {
            self.bring_block(id, cx);
        }
    }

    /// The block `id` was clicked, or put in front from the keyboard: not
    /// as the mouse passes over it, on its way to another.
    pub(in crate::player_window) fn note_front_block(&mut self, id: EntityId) {
        let blocks = self.block_ids();
        self.block_history
            .note(id, |other| !blocks.contains(&other));
        self.close_order.note(id, |other| !blocks.contains(&other));
    }

    /// The block `id` opened here, or moved in: once the one in front
    /// closes, it comes in front as one put in front then would, but
    /// `block.back` and `block.recent` pass it over till it's in front.
    pub(in crate::player_window) fn note_added_block(&mut self, id: EntityId) {
        let blocks = self.block_ids();
        self.close_order.note(id, |other| !blocks.contains(&other));
    }

    /// The block to put in front as the one in front closes: of those
    /// left, the one put in front, opened or moved in last.
    pub(in crate::player_window) fn front_after_close(&self) -> Option<EntityId> {
        let blocks = self.block_ids();
        self.close_order.recent(None, |id| blocks.contains(&id))
    }

    /// Brings the block `id` to the front from the keyboard, and shows a ring
    /// around it.
    ///
    /// A floating block goes above the other floating blocks. If a block is
    /// maximized, this one is maximized instead.
    pub fn bring_block(&mut self, id: EntityId, cx: &mut Context<Self>) {
        if self.maximized.is_some() {
            self.maximized = Some(id);
        }
        self.active = Some(id);
        self.keyboard_focus = true;
        self.opened = None;
        self.note_front_block(id);
        self.raise(id);
        self.blocks_changed(cx);
    }

    /// The block `id` was clicked, or the mouse went over it: shortcuts
    /// go to it, and it shows no ring.
    pub(in crate::player_window) fn activate(&mut self, id: EntityId, cx: &mut Context<Self>) {
        self.active = Some(id);
        self.keyboard_focus = false;
        self.opened = None;
        self.blocks_changed(cx);
    }

    /// The mouse moved: the block under it is in front, with no ring; but
    /// where Settings have the block clicked in front, the ring stays.
    pub(in crate::player_window) fn mouse_moved(&mut self, cx: &mut Context<Self>) {
        if mouse_brings_blocks(cx) && std::mem::take(&mut self.keyboard_focus) {
            self.blocks_changed(cx);
        }
    }

    pub(in crate::player_window) fn block_ids(&self) -> Vec<EntityId> {
        self.blocks.iter().map(|block| block.entity_id()).collect()
    }

    /// Moves the block in front in the direction `toward`, and keeps it in
    /// front.
    ///
    /// A block in the grid swaps places with its neighbor. A floating block
    /// moves to the next of nine positions: the corners, the middles of the
    /// sides, and the center. Nothing happens while a block is maximized.
    pub fn move_front_block(&mut self, toward: Toward, cx: &mut Context<Self>) {
        let Some(id) = self.active_block().map(|block| block.entity_id()) else {
            return;
        };
        if self.maximized.is_some() {
            return;
        }
        if self.floats(id) {
            self.step_float(id, toward);
        } else {
            let Some((from, to)) = self.place_of(id).zip(self.step(toward, cx)) else {
                return;
            };
            let other = self.blocks[to].entity_id();
            self.blocks.swap(from, to);
            self.arranged = self
                .arranged
                .take()
                .map(|arranged| arranged.swapped(id, other));
        }
        self.active = Some(id);
        self.keyboard_focus = true;
        self.blocks_changed(cx);
    }

    /// Where the block `toward` the one in front is, if there's one there:
    /// in the grid, or before or after it in their order, those that float
    /// last. Arranged by hand, as they're laid out.
    fn step(&self, toward: Toward, cx: &App) -> Option<usize> {
        let front = self.active_block()?.entity_id();
        let from = self.place_of(front)?;
        match (&self.arranged, toward) {
            (_, Toward::Previous | Toward::Next) => {
                let count = self.blocks.len();
                neighbor(from, count, count, toward)
            }
            _ if self.floats(front) => self.place_of(self.beside_float(front, toward, cx)?),
            (Some(arranged), _) => {
                let shown = self.fitted(arranged.clone(), cx);
                self.place_of(shown.neighbor(front, toward, self.room())?)
            }
            (None, _) => {
                let count = self.places_for(front);
                neighbor(from, count, columns(count, cx), toward)
            }
        }
    }
}

/// The place `toward` place `index` among `count` blocks in rows of
/// `columns`, as the grid lays them out, if there's a block there: across a
/// row and down a column, stopping at the edges, with the last block for
/// the one below in a last row too short to have it; or round the
/// window's order, back to the start after the last.
fn neighbor(index: usize, count: usize, columns: usize, toward: Toward) -> Option<usize> {
    if index >= count {
        return None;
    }
    let columns = columns.max(1);
    let (row, column) = (index / columns, index % columns);
    let last_row = (count - 1) / columns;
    let to = match toward {
        Toward::Left => (column > 0).then(|| index - 1),
        Toward::Right => (column + 1 < columns && index + 1 < count).then(|| index + 1),
        Toward::Up => (row > 0).then(|| index - columns),
        Toward::Down => (row < last_row).then(|| (index + columns).min(count - 1)),
        Toward::Previous => Some((index + count - 1) % count),
        Toward::Next => Some((index + 1) % count),
    };
    to.filter(|&to| to != index)
}

#[cfg(test)]
#[path = "tests/focus.rs"]
mod tests;
