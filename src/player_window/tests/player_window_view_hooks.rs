//! A test's hooks into a player window's view: how often it ticked and
//! moved its window, empty, and what draws its blocks.

use gpui::Entity;

use super::{Hooks, PlayerWindowView};
use crate::block::{Block, BlockView};

/// A test's hooks: what it counts, and what it has done.
#[derive(Default)]
pub(crate) struct Hooked {
    pub ticks: usize,
    /// Done once its blocks tick next, right after they did.
    pub once_ticked: Option<Box<dyn FnOnce()>>,
    pub window_moves: usize,
}

impl Hooks for Hooked {
    /// Counted.
    fn ticked(&mut self) {
        self.ticks += 1;
        if let Some(then) = self.once_ticked.take() {
            then();
        }
    }

    /// Counted.
    fn moved_window(&mut self) {
        self.window_moves += 1;
    }
}

impl PlayerWindowView {
    /// What draws the blocks, in the order the grid shows them.
    pub(crate) fn views(&self) -> Vec<Entity<BlockView>> {
        self.grid
            .slots
            .iter()
            .map(|slot| slot.view.clone())
            .collect()
    }

    /// What draws `block`.
    pub(crate) fn view_of(&self, block: &Entity<Block>) -> Option<Entity<BlockView>> {
        self.grid
            .slots
            .iter()
            .find(|slot| slot.block == *block)
            .map(|slot| slot.view.clone())
    }

    /// How many times the empty window has been moved by pressing it.
    pub(crate) fn window_moves(&self) -> usize {
        self.hooks.window_moves
    }
}
