//! Letting go of what the app keeps to be quicker: every player's frames
//! kept to seek onto, and the decoders the pool keeps for reuse. Each
//! fills again as the app goes on.

use std::sync::Arc;

use gpui::{App, Task};

use crate::media::decoder::pool;
use crate::media::frame_cache::FrameCache;

/// The frame cache of every player, each once, however many players
/// share it.
pub fn frame_caches(cx: &App) -> Vec<Arc<FrameCache>> {
    let mut caches: Vec<Arc<FrameCache>> = Vec::new();
    for block in crate::player_window::all::views(cx) {
        let Some(cache) = block.read(cx).player().frame_cache() else {
            continue;
        };
        if !caches.iter().any(|kept| Arc::ptr_eq(kept, &cache)) {
            caches.push(cache);
        }
    }
    caches
}

/// Let go of every frame each player's cache keeps, and close the
/// decoders the pool keeps, off the main thread: closing one waits on the
/// GPU.
pub fn clear(cx: &mut App) -> Task<()> {
    let caches = frame_caches(cx);
    cx.background_executor().spawn(async move {
        for cache in caches {
            cache.clear();
        }
        pool::global().drain();
    })
}

#[cfg(test)]
#[path = "tests/caches.rs"]
mod tests;
