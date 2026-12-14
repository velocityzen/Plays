//! A decoder opened for a stream: on the GPU where that's asked and it
//! can, else in software; and one from a pool, HEVC of more than one layer
//! given its base layer alone on the GPU.

use anyhow::{Context as _, Result, anyhow};
use ffmpeg::codec;
use ffmpeg_next as ffmpeg;

use crate::base_layer::BaseLayer;
use crate::pool::{Key, Pool, Pooled};
use crate::{Hardware, attach, instead_of};

/// How a decoder is opened.
#[derive(Clone, Copy)]
pub struct Opening<'a> {
    /// On the GPU, where it can.
    pub hardware: bool,
    /// How many threads it decodes on, on the GPU or not.
    pub threads: &'a dyn Fn(bool) -> usize,
    /// What's set on its context before it opens, besides its threads and
    /// a ProRes tag.
    pub set_up: &'a dyn Fn(&mut codec::context::Context),
}

impl Opening<'_> {
    /// As this, in software.
    pub fn in_software(self) -> Self {
        Self {
            hardware: false,
            ..self
        }
    }
}

/// A decoder for the stream of `parameters`, opened as `opening` says,
/// and the hardware it decodes on: on the GPU where it asks and the GPU
/// opens the stream, else in software.
///
/// FFmpeg picks libdav1d for AV1, which decodes only in software; its own
/// AV1 decoder, which decodes only on the GPU (`Hardware::only`), is
/// taken where the GPU decodes AV1. FFmpeg's format negotiation falls
/// back to software by itself where the GPU opens a stream it can't
/// decode (a profile or size it lacks).
pub fn open(
    parameters: &codec::Parameters,
    opening: Opening<'_>,
) -> Result<(ffmpeg::decoder::Video, Option<Hardware>)> {
    let mut context = codec::context::Context::from_parameters(parameters.clone())?;
    if let Some(tag) = prores_tag(parameters) {
        ffmpeg_safe::set_codec_tag(&mut context, tag);
    }
    (opening.set_up)(&mut context);
    let default = ffmpeg::decoder::find(context.id()).ok_or_else(|| {
        anyhow!(
            "there is no decoder for {}",
            format!("{:?}", parameters.id()).to_lowercase()
        )
    })?;
    let instead = opening.hardware.then(|| instead_of(&default)).flatten();
    let only = instead.is_some();
    let codec = instead.unwrap_or(default);
    let api = if opening.hardware {
        attach(&mut context, &codec)
    } else {
        None
    };
    // `safe` only exists with older FFmpeg versions, hence the struct update.
    #[allow(clippy::needless_update)]
    let config = codec::threading::Config {
        kind: codec::threading::Type::Frame,
        count: (opening.threads)(api.is_some()),
        ..Default::default()
    };
    context.set_threading(config);
    match (
        context.decoder().open_as(codec).and_then(|d| d.video()),
        api,
    ) {
        (Ok(decoder), _) => Ok((decoder, api.map(|api| Hardware { api, only }))),
        (Err(err), Some(api)) => {
            log::info!("{api} couldn't open this video ({err}); decoding in software");
            open(parameters, opening.in_software())
        }
        (Err(err), None) => Err(err).context("opening the video decoder"),
    }
}

/// A decoder of the stream of `parameters` from `pool`: one it keeps, of
/// the stream's key, where `reuse` and the GPU's asked for, else one
/// opened as `opening` says and held by it. With it, the hardware it
/// decodes on, and what keeps HEVC of more than one layer to its base
/// layer on the GPU, which takes that alone.
pub fn open_pooled(
    pool: &'static Pool,
    parameters: &codec::Parameters,
    opening: Opening<'_>,
    reuse: bool,
) -> Result<(Pooled, Option<Hardware>, Option<BaseLayer>)> {
    let base = opening
        .hardware
        .then(|| BaseLayer::of(parameters))
        .flatten();
    let used = base
        .as_ref()
        .map_or(parameters, |(_, parameters)| parameters);
    let key = Key::new(used, (opening.threads)(true));
    if opening.hardware
        && reuse
        && let Some(kept) = pool.take(&key)
    {
        let on = kept.hardware();
        return Ok((kept, on, base.map(|(base, _)| base)));
    }
    let (decoder, on) = open(used, opening)?;
    let decoder = pool.opened(decoder, key, on);
    let base = base.filter(|_| on.is_some()).map(|(base, _)| base);
    Ok((decoder, on, base))
}

/// A fourcc for ProRes its container gives none for (MKV), by which
/// VideoToolbox decodes it at all, and FFmpeg 4444 at its 12 bits, not
/// 10: 4444's for 4:4:4 pictures, 422 HQ's for 4:2:2, each decoding the
/// others of its kind.
fn prores_tag(parameters: &codec::Parameters) -> Option<u32> {
    if parameters.id() != codec::Id::PRORES || ffmpeg_safe::codec_tag(parameters) != 0 {
        return None;
    }
    let fourcc = match ffmpeg_safe::chroma_shift(parameters)? {
        0 => b"ap4h",
        1 => b"apch",
        _ => return None,
    };
    Some(u32::from_le_bytes(*fourcc))
}

#[cfg(test)]
#[path = "tests/open.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/open_properties.rs"]
mod properties;
