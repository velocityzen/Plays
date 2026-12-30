//! What all windows of the app share, and what two copies of would get in each
//! other's way.
//!
//! These are the hardware decoders, the caches of decoded frames, the hardware
//! encoders and the gamma. The app creates one [`Resources`] value at launch, and
//! gives clones of it to what plays, casts and saves media.

use std::fmt;
use std::sync::Arc;

use gpui::{App, Global};
use media::picture::Gamma;
use stream_server::Encoders;

/// The hardware, the memory and the gamma that all players, casts and clips
/// share.
///
/// Clones share the same values.
#[derive(Clone, Default)]
pub struct Resources {
    /// The decoders and the frame caches of all players. Casts and clips use
    /// the same decoders.
    pub media: media::Resources,
    /// The encoders of all casts and clips.
    ///
    /// They remember which hardware encoders work. If each cast had its own,
    /// the casts would try them at the same time, and use up the sessions of
    /// the hardware.
    pub encoders: Arc<Encoders>,
    /// The gamma of all players, as the settings have it.
    pub gamma: Gamma,
}

impl fmt::Debug for Resources {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Resources").finish_non_exhaustive()
    }
}

impl Global for Resources {}

impl Resources {
    /// Returns the values that the app shares.
    pub fn of(cx: &App) -> &Self {
        cx.global::<Self>()
    }
}

#[cfg(test)]
#[path = "tests/resources.rs"]
mod tests;
