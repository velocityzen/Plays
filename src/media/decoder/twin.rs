//! Every other run of a player's frames decoded on a second decoder, on a
//! thread of its own (`decoders::decoding`), while its own decoder decodes
//! the runs between: played faster than real time on hardware that
//! decodes a frame at a time, waiting for each, two decoders at once
//! decode more frames a second than one. A run goes from a keyframe that
//! closes off those before it (`Keyframes::closes`) to the next, and each
//! decoder decodes its runs to their end, so neither needs anything of the
//! other's.

use std::sync::Arc;

#[cfg(test)]
pub(in crate::media::decoder) use decoders::decoding::Seen as Watch;
use decoders::decoding::{Decoding, Options, Watch as Told};
pub(super) use decoders::decoding::{Job, Out};
use decoders::{Decoder, Setup};
use ffmpeg::codec;
use ffmpeg_next as ffmpeg;

use super::pool;
use crate::media::decoder::Shared;
use crate::media::details::sample_bits;

/// The second decoder, on its thread, stopped once this is let go of.
pub(super) type Twin = Decoding;

/// How many bytes of frames a decoder decodes ahead of those being
/// queued, at most, while the other's are: 4K at 60 fps with a keyframe
/// every 0.2 s, its runs 12 frames, has 21, so each decoder decodes a run
/// whole while the other's is queued.
const AHEAD_BYTES: usize = 256 << 20;

/// How many frames a decoder decodes ahead of those being queued, at
/// least and at most, however big they are.
const AHEAD_FRAMES: std::ops::RangeInclusive<usize> = 6..=60;

/// How many packets the twin's given ahead of those it's decoded, at most:
/// enough for its runs to be given whole, so its decoder decodes the next
/// run of its own meanwhile.
pub(super) const PACKETS_AHEAD: usize = 120;

/// How many frames a decoder decodes ahead of those being queued, at most,
/// of the stream of `parameters`: as many as `AHEAD_BYTES` holds of them.
pub(super) fn most_ahead(parameters: &codec::Parameters) -> usize {
    // SAFETY: the parameters are a stream's, read while they're borrowed.
    let (width, height, bits) = unsafe {
        let raw = parameters.as_ptr();
        let bits = sample_bits((*raw).bits_per_raw_sample, (*raw).codec_id);
        ((*raw).width, (*raw).height, bits)
    };
    frames_ahead(width, height, bits)
}

/// How many frames of `width` by `height`, of samples `bits` long, fit in
/// `AHEAD_BYTES` decoded on the GPU, within `AHEAD_FRAMES`: their chroma
/// half as big as their luma, a sample of more than 8 bits taking 2 bytes.
fn frames_ahead(width: i32, height: i32, bits: Option<u32>) -> usize {
    let pixels = usize::try_from(width).unwrap_or(0) * usize::try_from(height).unwrap_or(0);
    let sample = if bits.is_some_and(|bits| bits > 8) {
        2
    } else {
        1
    };
    let frame = pixels * sample * 3 / 2;
    (AHEAD_BYTES / frame.max(1)).clamp(*AHEAD_FRAMES.start(), *AHEAD_FRAMES.end())
}

/// Decode the stream of `parameters` on the GPU, opened as `setup` says,
/// for the player `name`, whose decode thread `shared` wakes as frames
/// come out, no more than `most_ahead` frames ahead of those taken; `None`
/// where no thread can be had. Its thread's gone where the GPU can't
/// decode the stream, or keeps failing on it.
pub(super) fn spawn(
    parameters: codec::Parameters,
    setup: Setup,
    shared: Arc<Shared>,
    name: &str,
    most_ahead: usize,
) -> Option<Twin> {
    let own_name = name.to_owned();
    let open = move || match Decoder::open(pool::global(), &parameters, true, setup) {
        Ok(decoder) if decoder.hardware().is_some() => Some(decoder),
        Ok(_) => {
            log::info!("{own_name}: no second video decoder on the GPU");
            None
        }
        Err(err) => {
            log::warn!("{own_name}: opening a second video decoder: {err:#}");
            None
        }
    };
    let options = Options {
        most_ahead,
        in_memory: false,
        gpu_only: true,
        playing: false,
    };
    let watch = Arc::new(Player {
        shared,
        name: name.to_owned(),
    });
    Decoding::spawn(&format!("{name} 2"), open, options, watch)
        .inspect_err(|err| log::warn!("{name}: couldn't start a second video decoder: {err}"))
        .ok()
}

/// The player a second decoder decodes for.
struct Player {
    shared: Arc<Shared>,
    name: String,
}

impl Told for Player {
    fn ring(&self) {
        self.shared.ring();
        #[cfg(test)]
        crate::testing::changed();
    }

    /// The block says it can't play rather than waiting for ever, unless
    /// it's closed meanwhile, with nobody looking.
    fn failed(&self, why: &str) {
        if self.shared.stopped() {
            return;
        }
        let failed = format!("the decoder stopped: {why}");
        log::error!("{}: {failed}", self.name);
        self.shared.fail(failed);
    }

    #[cfg(test)]
    fn packet(&self) {
        self.shared.take(self.shared.slowed());
        assert!(!self.shared.panics_twin(), "panicking for a test");
    }

    #[cfg(test)]
    fn frame(&self) {
        self.shared.decoded_twinned_one();
    }
}

#[cfg(test)]
#[path = "tests/twin.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/twin_samples.rs"]
mod samples;
