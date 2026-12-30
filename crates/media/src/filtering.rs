//! The video filters of a block, which is one video pane of the window.
//!
//! Frames are deinterlaced, deblocked and debanded on the GPU by the `filters` crate,
//! right after they are decoded and before they are scaled. The user can
//! change the filters during playback, and the next frame uses the new choice.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use filters::{Deband, Deblock, Filters};

/// The filters of a block, shared with the decoder threads of its players.
#[derive(Clone, Default)]
pub struct SharedFilters(Arc<AtomicU8>);

/// Where `Filters` are in the bits shared.
const DEINTERLACE: u8 = 1;
const DEBLOCK_LIGHT: u8 = 2;
const DEBLOCK_STRONG: u8 = 4;
const DEBAND_LIGHT: u8 = 8;
const DEBAND_STRONG: u8 = 16;

impl SharedFilters {
    /// Returns the current filters.
    pub fn get(&self) -> Filters {
        let bits = self.0.load(Ordering::Relaxed);
        let deblock = match bits & (DEBLOCK_LIGHT | DEBLOCK_STRONG) {
            DEBLOCK_LIGHT => Deblock::Light,
            DEBLOCK_STRONG => Deblock::Strong,
            _ => Deblock::Off,
        };
        let deband = match bits & (DEBAND_LIGHT | DEBAND_STRONG) {
            DEBAND_LIGHT => Deband::Light,
            DEBAND_STRONG => Deband::Strong,
            _ => Deband::Off,
        };
        Filters {
            deinterlace: bits & DEINTERLACE != 0,
            deblock,
            deband,
        }
    }

    /// Changes the filters for the frames that are decoded from now on.
    pub fn set(&self, filters: Filters) {
        let deblock = match filters.deblock {
            Deblock::Off => 0,
            Deblock::Light => DEBLOCK_LIGHT,
            Deblock::Strong => DEBLOCK_STRONG,
        };
        let deband = match filters.deband {
            Deband::Off => 0,
            Deband::Light => DEBAND_LIGHT,
            Deband::Strong => DEBAND_STRONG,
        };
        let deinterlace = if filters.deinterlace { DEINTERLACE } else { 0 };
        self.0
            .store(deinterlace | deblock | deband, Ordering::Relaxed);
    }
}

#[cfg(test)]
#[path = "tests/filtering.rs"]
mod tests;
