//! What a block has done to its video's frames as they're decoded,
//! before anything scales them: deinterlaced and deblocked on the GPU
//! (`filters`), as the block asks, from frame to frame.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use filters::{Deblock, Filters};

thread_local! {
    /// The filters of the block whose frames this thread decodes, a
    /// player's decoder thread (`SharedFilters::follow`).
    static PLAYER_FILTERS: RefCell<Option<SharedFilters>> = const { RefCell::new(None) };
}

/// A block's filters, shared with its players' decoder threads, which
/// filter its frames by them as they're decoded.
#[derive(Clone, Default)]
pub struct SharedFilters(Arc<AtomicU8>);

/// Where `Filters` are in the bits shared.
const DEINTERLACE: u8 = 1;
const LIGHT: u8 = 2;
const STRONG: u8 = 4;

impl SharedFilters {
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

    pub fn set(&self, filters: Filters) {
        let deblock = match filters.deblock {
            Deblock::Off => 0,
            Deblock::Light => LIGHT,
            Deblock::Strong => STRONG,
        };
        let deinterlace = if filters.deinterlace { DEINTERLACE } else { 0 };
        self.0.store(deinterlace | deblock, Ordering::Relaxed);
    }

    /// Filter frames decoded on this thread by them from now on: a
    /// player's decoder thread.
    pub fn follow(&self) {
        PLAYER_FILTERS.set(Some(self.clone()));
    }
}

/// How frames decoded on this thread are filtered: as the block whose
/// decoder thread it is asks, or not at all on any other.
pub fn asked() -> Filters {
    PLAYER_FILTERS
        .with_borrow(|filters| filters.as_ref().map(SharedFilters::get).unwrap_or_default())
}

#[cfg(test)]
#[path = "tests/filtering.rs"]
mod tests;
