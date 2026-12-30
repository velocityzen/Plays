//! What this Plays can do, as it tells other copies of Plays.
//!
//! It reports the codecs that the GPU decodes and the HDR formats that the
//! screens show. It also reports the size of the largest screen in pixels, and
//! the number of audio channels.

use std::collections::BTreeSet;

use decoders::Devices;
use ffmpeg::codec::Id;
use gpui::App;
use peers::{Capabilities, Codec, Hdr, MAX_CHANNELS, MAX_PIXELS};

use crate::audio::{AudioEngine, Route};
use crate::cast::plays;
use crate::ffmpeg;
use crate::screens::{self, Screen};

/// Returns the codecs that `devices`, the GPU of this computer, decode. Each
/// kind of ProRes is a separate codec.
///
/// This call is slow, because it opens the GPU. Call it once, and not on the
/// main thread.
pub fn hardware_decodes(devices: &Devices) -> BTreeSet<Codec> {
    said_decoded(
        |codec| devices.hardware_decodes(codec),
        |prores| devices.prores_hardware_decodes(prores),
    )
}

/// The codecs the system says the GPU decodes, as `codec` says of each
/// codec and `prores` of each kind of ProRes.
pub(super) fn said_decoded(
    codec: impl Fn(Id) -> bool,
    prores: impl Fn(decoders::ProRes) -> bool,
) -> BTreeSet<Codec> {
    Codec::ALL
        .into_iter()
        .filter(|&each| match plays::prores(each) {
            Some(kind) => prores(kind),
            None => codec(id(each)),
        })
        .collect()
}

/// Returns the FFmpeg id of `codec`. All kinds of ProRes have the same id.
pub fn id(codec: Codec) -> Id {
    match codec {
        Codec::H264 => Id::H264,
        Codec::Hevc => Id::HEVC,
        Codec::Vp9 => Id::VP9,
        Codec::Av1 => Id::AV1,
        Codec::ProResProxy
        | Codec::ProResLt
        | Codec::ProRes422
        | Codec::ProResHq
        | Codec::ProRes4444
        | Codec::ProRes4444Xq => Id::PRORES,
    }
}

/// Returns what this Plays can do now. `decodes` is the result of
/// [`hardware_decodes`].
pub fn now(decodes: &BTreeSet<Codec>, cx: &App) -> Capabilities {
    let channels = match AudioEngine::route(cx) {
        Some(Route::Device { playing, .. }) => Some(playing.channels),
        _ => None,
    };
    of(
        decodes,
        &screens::connected(cx),
        |screen| screens::pixels(screen, cx),
        |screen| screens::shows_hdr(screen, cx),
        channels,
    )
}

/// Returns what a Plays with these codecs, screens and audio channels can do.
///
/// `pixels` returns the size of a screen, and `show_hdr` returns whether it
/// shows HDR. One HDR screen is enough to report all HDR formats. The size and
/// the number of channels are limited to what an announcement can contain
/// (`peers::MAX_PIXELS` and `peers::MAX_CHANNELS`).
pub fn of(
    decodes: &BTreeSet<Codec>,
    screens: &[Screen],
    pixels: impl Fn(&Screen) -> (u32, u32),
    show_hdr: impl Fn(&Screen) -> bool,
    channels: Option<u16>,
) -> Capabilities {
    let hdr = if screens.iter().any(show_hdr) {
        Hdr::ALL.into()
    } else {
        BTreeSet::new()
    };
    let screen = screens
        .iter()
        .map(pixels)
        .filter(|&(across, down)| across > 0 && down > 0)
        .max_by_key(|&(across, down)| u64::from(across) * u64::from(down))
        .map(|(across, down)| (across.min(MAX_PIXELS), down.min(MAX_PIXELS)));
    Capabilities {
        decodes: decodes.clone(),
        hdr,
        screen,
        channels: channels
            .filter(|&channels| channels > 0)
            .map(|channels| channels.min(MAX_CHANNELS)),
    }
}

#[cfg(test)]
#[path = "tests/capabilities.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/capabilities_properties.rs"]
mod properties;
