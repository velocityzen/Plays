//! Where a player's decoding tells a test what it does, and asks how the
//! test slows or fails it: its hooks. Each does nothing but in a test, so
//! a build that isn't one has none of a test's fields, and its hooks
//! compile to nothing. A test's are in `tests/shared_hooks.rs`.

use std::time::Duration;

use crate::media::clock::Time;

/// The hooks a player's decoding calls: none, but in a test.
#[cfg(not(test))]
pub(super) type Hooked = Unhooked;
#[cfg(test)]
pub(super) use super::shared::hooks::Hooked;

/// No hooks: each does nothing.
#[derive(Default)]
pub(super) struct Unhooked;

impl Hooks for Unhooked {}

/// What a player's decoding tells a test as it goes, and asks of it.
pub(super) trait Hooks {
    /// The decode thread's doorbell rings.
    fn ringing(&self) {}

    /// The decode thread starts a wait for its doorbell.
    fn waiting(&self) {}

    /// The decode thread's wait ends.
    fn waited(&self) {}

    /// Something a test may wait for changed.
    fn changed(&self) {}

    /// The decode thread is to say all of it is queued.
    fn all_queued(&self) {}

    /// A read waiting on the network gives up, as the player went away.
    fn stop_interrupts(&self) {}

    /// A read waiting on the network gives up for a seek.
    fn seek_interrupts(&self) {}

    /// How long a refresh of the screen lasts was worked out again.
    fn refresh_worked_out(&self) {}

    /// How long decoding each of the picture's packets takes, at least.
    fn decoding_takes(&self) -> Duration {
        Duration::ZERO
    }

    /// Take `took` of `time` on this thread.
    fn take(&self, _time: &Time, _took: Duration) {}

    /// The decode thread is in the middle of a packet of the picture.
    fn decoding(&self) {}

    /// A picture is to be made, on `time`.
    fn converting(&self, _time: &Time) {}

    /// What converting a frame on the GPU gave, or a failure in its place.
    #[cfg(target_os = "macos")]
    fn converted<T>(&self, converted: anyhow::Result<T>) -> anyhow::Result<T> {
        converted
    }

    /// A picture is to be made apart from where its frame decoded.
    fn making_apart(&self) {}

    /// A picture was made apart.
    fn made_apart(&self) {}

    /// The second decoder is to decode a packet, on `time`.
    fn twin_decoding(&self, _time: &Time) {}

    /// A frame came out of the second decoder.
    fn twin_decoded(&self) {}

    /// The subtitles it opens with are to be picked, on `time`.
    fn picking(&self, _time: &Time) {}

    /// A frame was queued following another player of the file.
    fn followed(&self) {}
}

#[cfg(test)]
#[path = "tests/hooks.rs"]
mod tests;
