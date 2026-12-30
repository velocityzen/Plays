//! The contents of the caches that make playback faster, and the command that
//! empties them.
//!
//! These are the frames that each player keeps for quick seeks, and the
//! decoders that the decoder pool keeps for reuse. Both fill again as the app
//! runs.

use std::sync::Arc;

use gpui::{App, Task};

use crate::resources::Resources;
use media::frame_cache::FrameCache;

/// Returns the frame caches of all players. A cache that several players share
/// is in the list once.
pub fn frame_caches(cx: &App) -> Vec<Arc<FrameCache>> {
    let mut caches: Vec<Arc<FrameCache>> = Vec::new();
    for block in crate::player_window::all::blocks(cx) {
        let Some(cache) = block.read(cx).player().frame_cache() else {
            continue;
        };
        if !caches.iter().any(|kept| Arc::ptr_eq(kept, &cache)) {
            caches.push(cache);
        }
    }
    caches
}

/// Removes all frames from the frame caches, and closes the unused decoders in
/// the pool.
///
/// The work runs in the background, because closing a decoder waits for the
/// GPU. Keep or detach the task, because dropping it cancels the work.
pub fn clear(cx: &mut App) -> Task<()> {
    let caches = frame_caches(cx);
    let decoders = Resources::of(cx).media.decoders.clone();
    cx.background_executor().spawn(async move {
        for cache in caches {
            cache.clear();
        }
        decoders.drain();
    })
}

#[cfg(test)]
#[path = "tests/caches.rs"]
mod tests;
