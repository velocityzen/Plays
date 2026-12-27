//! The video filters of a block, which is one video pane of the window.
//!
//! Frames are deinterlaced and deblocked on the GPU by the `filters` crate,
//! right after they are decoded and before they are scaled. The user can
//! change the filters during playback, and the next frame uses the new choice.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use filters::{Deblock, Filters};

thread_local! {
    /// The filters of the block whose frames this thread decodes, a
    /// player's decoder thread (`SharedFilters::follow`).
    static PLAYER_FILTERS: RefCell<Option<SharedFilters>> = const { RefCell::new(None) };
}

/// The filters of a block, shared with the decoder threads of its players.
#[derive(Clone, Default)]
pub struct SharedFilters(Arc<AtomicU8>);

/// Where `Filters` are in the bits shared.
const DEINTERLACE: u8 = 1;
const LIGHT: u8 = 2;
const STRONG: u8 = 4;

impl SharedFilters {
    /// Returns the current filters.
    pub fn get(&self) -> Filters {
        let bits = self.0.load(Ordering::Relaxed);
        let deblock = match bits & (LIGHT | STRONG) {
            LIGHT => Deblock::Light,
            STRONG => Deblock::Strong,
            _ => Deblock::Off,
        };
        Filters {
            deinterlace: bits & DEINTERLACE != 0,
            deblock,
        }
    }

    /// Changes the filters for the frames that are decoded from now on.
    pub fn set(&self, filters: Filters) {
        let deblock = match filters.deblock {
            Deblock::Off => 0,
            Deblock::Light => LIGHT,
            Deblock::Strong => STRONG,
        };
        let deinterlace = if filters.deinterlace { DEINTERLACE } else { 0 };
        self.0.store(deinterlace | deblock, Ordering::Relaxed);
    }

    /// Applies these filters to all frames that the current thread decodes
    /// from now on.
    ///
    /// The decoder thread of a player calls this once. Later calls of
    /// [`set`](Self::set) also reach that thread.
    pub fn follow(&self) {
        PLAYER_FILTERS.set(Some(self.clone()));
    }
}

/// Returns the filters for the frames that the current thread decodes.
///
/// These are the filters that the thread follows. A thread that follows none
/// gets no filters.
pub fn current_filters() -> Filters {
    PLAYER_FILTERS
        .with_borrow(|filters| filters.as_ref().map(SharedFilters::get).unwrap_or_default())
}

#[cfg(test)]
#[path = "tests/filtering.rs"]
mod tests;
