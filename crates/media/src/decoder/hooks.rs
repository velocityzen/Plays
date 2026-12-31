//! Hooks for tests in the decoding, the previews and the prefetching of a
//! player.
//!
//! The code calls a hook to tell a test what happens, and to let a test slow
//! it down, hold it or make it fail. In a normal build, the hooks have no data
//! and compile to nothing. The versions for tests are in
//! `tests/<file>_hooks.rs`, where `<file>` is the file that calls them.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use decoders::Decoder;
use decoders::decoding::Decoding;

pub(super) use test_hooks::{Count, Counting, Unhooked, changed};

use super::demux::{Demuxer, Feed};
use super::prefetch::Around;
use super::preview::Previewed;
use super::rest::Limits;
use crate::clock::Time;
use crate::source::Source;

/// The hooks a player's decoding calls: none, but in a test.
#[cfg(not(any(test, feature = "testing")))]
pub(super) type Hooked = Unhooked;
#[cfg(any(test, feature = "testing"))]
pub(super) use super::shared::hooks::Hooked;

/// The hooks a player's previewing calls: none, but in a test.
#[cfg(not(any(test, feature = "testing")))]
pub(super) type PreviewHooked = Unhooked;
#[cfg(any(test, feature = "testing"))]
pub(super) use super::preview::hooks::PreviewHooked;

/// The hooks a player's prefetching calls: none, but in a test.
#[cfg(not(any(test, feature = "testing")))]
pub(super) type PrefetchHooked = Unhooked;
#[cfg(any(test, feature = "testing"))]
pub(super) use super::prefetch::hooks::PrefetchHooked;

impl Hooks for Unhooked {}

impl PreviewHooks for Unhooked {}

impl PrefetchHooks for Unhooked {}

/// What a player's decoding tells a test as it goes, and asks of it.
pub(super) trait Hooks {
    /// The demux thread of the file `name` starts.
    fn demuxing(&self, _name: &str) {}

    /// What the demux thread of the file `name` reads of `feed`: all of
    /// it, as it is.
    fn fed<F: Feed>(&self, feed: F, _name: &str) -> impl Feed + use<Self, F> {
        feed
    }

    /// A demux thread is to start, to fill `demuxer`.
    fn demux_starts(&self, _demuxer: &Arc<Demuxer>) {}

    /// The decode thread is to open `source`.
    fn opening(&self, _source: &Source) {}

    /// The decode thread knows what's in `source`, and has read none of
    /// its packets yet.
    fn known(&self, _source: &Source) {}

    /// The decode thread is to look for the cover of its file, one of sound
    /// with none in its tags that FFmpeg reads.
    fn looking_for_cover(&self) {}

    /// The cover file at `path` is to be opened.
    fn opening_cover(&self, _path: &Path) {}

    /// The decode thread's doorbell rings.
    fn ringing(&self) {}

    /// The decode thread starts a wait for its doorbell, of `most` at
    /// most, or till it rings.
    fn waiting(&self, _most: Option<Duration>) {}

    /// The decode thread's wait, not over yet, sleeps `till` then by the
    /// system's clock, or till it's rung: as it starts, and again each
    /// time its time moves on.
    fn sleeping(&self, _till: Option<Instant>) {}

    /// The decode thread's wait ends.
    fn waited(&self) {}

    /// The decode thread is to say all of its sound is queued.
    fn sound_queued(&self) {}

    /// The decode thread is to say all of it is queued.
    fn all_queued(&self) {}

    /// A read waiting on the network gives up, as the player went away.
    fn stop_interrupts(&self) {}

    /// A read waiting on the network gives up for a seek.
    fn seek_interrupts(&self) {}

    /// A read waiting on the network goes on, though a seek waits for it.
    fn seek_waits_for_read(&self) {}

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

    /// A second video decoder started, `twin`, given nothing yet.
    fn twin_starts(&self, _twin: &Decoding) {}

    /// The picture's own decoder, `decoder`, gave the frames it had.
    fn own_decoded(&self, _decoder: &Decoder) {}

    /// The GPU declined the second decoder's stream, or kept failing on
    /// it: it stops.
    fn twin_declined(&self) {}

    /// The second decoder is to decode a packet, on `time`.
    fn twin_decoding(&self, _time: &Time) {}

    /// A frame came out of the second decoder.
    fn twin_decoded(&self) {}

    /// The subtitles it opens with are to be picked, on `time`.
    fn picking(&self, _time: &Time) {}

    /// It starts looking for the files beside its file, on a thread of
    /// their own, which keeps what this hands back till it's done.
    fn looking_for_files(&self) -> impl Send + use<Self> {}

    /// It looks for them on this thread.
    fn looking_here(&self) {}

    /// A frame was queued following another player of the file.
    fn followed(&self) {}

    /// What waking its video decoder takes: as long as `measured`, or as a
    /// test says.
    fn waking(&self, measured: Option<Duration>) -> Option<Duration> {
        measured
    }

    /// How long it's paused before it rests, and so on.
    fn rest_limits(&self) -> Limits {
        Limits::default()
    }

    /// Its video decoder rests from now on, or is awake again.
    fn resting(&self, _rests: bool) {}
}

/// What a player's previewing tells a test as it goes, and asks of it.
pub(super) trait PreviewHooks {
    /// It shows `previewed` for the spot counted `changes`.
    fn shown(&self, _changes: u64, _previewed: &Previewed) {}

    /// It shows a spot from the frame cache.
    fn cached(&self) {}

    /// It read a packet, `read` seconds in, if that's known.
    fn read(&self, _read: Option<f64>) {}

    /// It's to decode a packet to a spot, on `time`.
    fn decoding(&self, _time: &Time) {}

    /// It decodes afresh, from a keyframe.
    fn starting(&self) {}

    /// Its thread did all it had to, and is to say that it ended.
    fn ending(&self) {}

    /// Its thread runs from now on, or is over.
    fn runs(&self, _runs: bool) {}

    /// Its thread's decoder is open, or no more.
    fn opened(&self, _open: bool) {}
}

/// What a player's prefetching tells a test as it goes, and asks of it.
pub(super) trait PrefetchHooks {
    /// It's to be told what's wanted, `around`, by this thread.
    fn wanting(&self, _around: Option<Around>) {}

    /// Its thread took in what it was told is wanted.
    fn told(&self) {}

    /// It waits to be told what's wanted, with nothing to do, or waits no
    /// more.
    fn idle(&self, _waits: bool) {}

    /// Its decoder decodes on `threads` threads.
    fn decoding_on(&self, _threads: i32) {}

    /// It's to decode a packet.
    fn decoding(&self) {}

    /// It carried a task out around `around`, to the end.
    fn carried_out(&self, _around: Around) {}
}

#[cfg(test)]
#[path = "tests/hooks.rs"]
mod tests;
