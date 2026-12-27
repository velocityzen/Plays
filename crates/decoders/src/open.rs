//! Functions that open a decoder, on the GPU or in software.

use ffmpeg::codec;
use ffmpeg_next as ffmpeg;

use crate::base_layer::BaseLayer;
use crate::pool::{Key, Pool, Pooled};
use crate::{Error, Hardware, Result, attach, hardware_alternative};

/// The options for opening a decoder.
#[derive(Clone, Copy)]
pub struct Opening<'a> {
    /// Whether to use the GPU if possible.
    pub hardware: bool,
    /// Returns the number of threads for the decoder. The argument is whether
    /// the decoder uses the GPU.
    pub threads: &'a dyn Fn(bool) -> usize,
    /// Changes the context of the decoder before it opens. The number of
    /// threads is set after this.
    pub set_up: &'a dyn Fn(&mut codec::context::Context),
}

impl Opening<'_> {
    /// Returns the same options without the GPU.
    pub fn in_software(self) -> Self {
        Self {
            hardware: false,
            ..self
        }
    }
}

/// Opens a decoder for a stream, and returns it with the hardware that it
/// uses.
///
/// The decoder uses the GPU if `opening` allows it and the GPU accepts the
/// stream. Otherwise it works in software, and the hardware is `None`.
///
/// FFmpeg can change to software by itself later, for example if the GPU does
/// not support the profile or the size of the stream. Use
/// [`is_hardware_frame`](crate::is_hardware_frame) to check a frame.
///
/// # Errors
///
/// Returns [`Error::NoDecoder`] if FFmpeg has no decoder for the codec.
/// Returns [`Error::Open`] if the decoder cannot be opened in software either.
pub fn open(
    parameters: &codec::Parameters,
    opening: Opening<'_>,
) -> Result<(ffmpeg::decoder::Video, Option<Hardware>)> {
    let mut context =
        codec::context::Context::from_parameters(parameters.clone()).map_err(Error::Open)?;
    if let Some(tag) = prores_tag(parameters) {
        ffmpeg_safe::set_codec_tag(&mut context, tag);
    }
    (opening.set_up)(&mut context);
    let default = ffmpeg::decoder::find(context.id()).ok_or(Error::NoDecoder(parameters.id()))?;
    let instead = opening
        .hardware
        .then(|| hardware_alternative(&default))
        .flatten();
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
        (Err(err), None) => Err(Error::Open(err)),
    }
}

/// Gets a decoder for a stream from `pool`, or opens a new one that returns to
/// `pool` later.
///
/// If `reuse` is `true` and `opening` allows the GPU, the function first looks
/// for a decoder that the pool kept for the same stream. If there is none, it
/// opens one in the same way as [`open`].
///
/// The result has three parts: the decoder, the hardware that it uses, and a
/// filter. If there is a filter, the decoder accepts only the base layer of
/// the stream. Pass each packet through [`BaseLayer::packet`] first.
///
/// # Errors
///
/// Returns [`Error::NoDecoder`] if FFmpeg has no decoder for the codec.
/// Returns [`Error::Open`] if the decoder cannot be opened in software either.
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
    let decoder = pool.register(decoder, key, on);
    let base = base.filter(|_| on.is_some()).map(|(base, _)| base);
    Ok((decoder, on, base))
}

/// A fourcc for ProRes its container gives none for (MKV), by which
/// VideoToolbox decodes it at all, and FFmpeg 4444 at its 12 bits, not
/// 10: 4444's for 4:4:4 pictures, 422 HQ's for 4:2:2, each decoding the
/// others of its kind.
pub(crate) fn prores_tag(parameters: &codec::Parameters) -> Option<u32> {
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
