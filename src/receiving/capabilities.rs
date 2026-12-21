//! What this Plays tells other Plays it can do: the codecs its GPU
//! decodes, as the system says; the HDR its screens show; its largest
//! screen, in pixels; and the channels of the device its sound plays on.

use std::collections::BTreeSet;

use ffmpeg::codec::Id;
use gpui::App;
use peers::{Capabilities, Codec, Hdr, MOST_CHANNELS, MOST_PIXELS};

use crate::audio::{AudioEngine, Route};
use crate::cast::plays;
use crate::ffmpeg;
use crate::screens::{self, Screen};

/// The codecs this computer's GPU decodes, as its system says, ProRes by
/// each of its kinds: slow to ask, as it opens the GPU, so asked once and
/// off the main thread.
pub fn hardware_decodes() -> BTreeSet<Codec> {
    said_decoded(
        decoders::hardware_decodes,
        decoders::prores_hardware_decodes,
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

/// FFmpeg's id of `codec`.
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

/// What it can do now, its GPU decoding `decodes`.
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

/// What it can do with `screens`, of these `pixels`, where those that
/// `show_hdr` show HDR, and sound of `channels`: each as much as an advert
/// says (`peers::MOST_PIXELS`, `peers::MOST_CHANNELS`), where it has more.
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
        .map(|(across, down)| (across.min(MOST_PIXELS), down.min(MOST_PIXELS)));
    Capabilities {
        decodes: decodes.clone(),
        hdr,
        screen,
        channels: channels
            .filter(|&channels| channels > 0)
            .map(|channels| channels.min(MOST_CHANNELS)),
    }
}

#[cfg(test)]
#[path = "tests/capabilities.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/capabilities_properties.rs"]
mod properties;
