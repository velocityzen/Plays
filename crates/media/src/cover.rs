//! The cover art of a player: how it shows, and how a speaker gets it.
//!
//! A cover comes from the tags of the file, from a cover file beside it, or
//! from another device that sent the media (`Cover`).

use std::sync::Arc;

use gpui::RenderImage;

/// A cover found: as it shows, and as its file holds it.
pub(crate) struct Found {
    pub image: Arc<RenderImage>,
    pub coded: Arc<[u8]>,
}

impl Found {
    /// As it shows, for a speaker too. That may take a while: not for the UI
    /// thread.
    pub(crate) fn shown(self) -> Shown {
        Shown {
            for_speakers: for_speakers(&self.image, self.coded),
            image: self.image,
        }
    }
}

/// A cover that shows, and the file of it for a speaker, where one could be
/// made.
pub(crate) struct Shown {
    pub image: Arc<RenderImage>,
    pub for_speakers: Option<Arc<[u8]>>,
}

/// What is known of a file's cover: its own, or the one sent for where it
/// has none (`cover_file::show_sent`).
pub(crate) enum Cover {
    /// Its file is still looked through; and where the one sent is.
    Looking(Sent),
    /// Its file has none, and the one sent is on its way: that shows once
    /// it's here.
    Waiting,
    /// There is none, or it was taken.
    None,
    Shown(Shown),
}

/// Where the cover sent is while its file is looked through.
#[derive(Default)]
pub(crate) enum Sent {
    /// None was sent, or it can't be had.
    #[default]
    None,
    Coming,
    Came(Shown),
}

impl Default for Cover {
    fn default() -> Self {
        Self::Looking(Sent::None)
    }
}

impl Cover {
    /// Its file is looked through, and has the cover `own`, if any: that
    /// shows, unless one does already; else the one sent, once it's here.
    pub(crate) fn found(&mut self, own: Option<Shown>) {
        *self = match (std::mem::take(self), own) {
            (Self::Shown(shown), _) | (_, Some(shown)) => Self::Shown(shown),
            (Self::Looking(Sent::Came(sent)), None) => Self::Shown(sent),
            (Self::Looking(Sent::Coming) | Self::Waiting, None) => Self::Waiting,
            (Self::Looking(Sent::None) | Self::None, None) => Self::None,
        };
    }

    /// One is sent for where it has none: whether that shows isn't known
    /// before it's here.
    pub(crate) fn sent(&mut self) {
        *self = match std::mem::take(self) {
            Self::Looking(_) => Self::Looking(Sent::Coming),
            Self::Waiting | Self::None => Self::Waiting,
            Self::Shown(shown) => Self::Shown(shown),
        };
    }

    /// The one sent is here, or can't be had: it shows if it's waited for,
    /// else is kept till its file is looked through.
    pub(crate) fn came(&mut self, sent: Option<Shown>) {
        *self = match std::mem::take(self) {
            Self::Looking(Sent::Coming) => Self::Looking(sent.map_or(Sent::None, Sent::Came)),
            Self::Waiting => sent.map_or(Self::None, Self::Shown),
            other => other,
        };
    }

    /// Whether what shows, if anything, is there: no other is to come.
    pub(crate) fn is_known(&self) -> bool {
        matches!(self, Self::None | Self::Shown(_))
    }

    /// The one that shows.
    pub(crate) fn shown(&self) -> Option<&Shown> {
        match self {
            Self::Shown(shown) => Some(shown),
            Self::Looking(_) | Self::Waiting | Self::None => None,
        }
    }

    /// The one that shows, taken: none is left.
    pub(crate) fn take(&mut self) -> Option<Shown> {
        match std::mem::take(self) {
            Self::Shown(shown) => {
                *self = Self::None;
                Some(shown)
            }
            other => {
                *self = other;
                None
            }
        }
    }
}

/// The most of a cover a speaker is sent as its file holds it, in bytes:
/// sending one holds the sound up, and Apple's senders send a JPEG of 600
/// pixels a side, of about 200 kB.
const MAX_SPEAKER: usize = 512 * 1024;

/// The longest side of a cover made smaller for a speaker, in pixels.
const SPEAKER_SIDE: u32 = 600;

/// A cover for a speaker: `coded`, as its file holds it, if that's a JPEG
/// or a PNG of at most `MAX_SPEAKER` bytes; else `image`, as it shows, as
/// a JPEG of at most `SPEAKER_SIDE` pixels a side.
fn for_speakers(image: &RenderImage, coded: Arc<[u8]>) -> Option<Arc<[u8]>> {
    let shown = coded.starts_with(&[0xff, 0xd8, 0xff]) || coded.starts_with(b"\x89PNG\r\n\x1a\n");
    if shown && coded.len() <= MAX_SPEAKER {
        return Some(coded);
    }
    let size = image.size(0);
    let width = u32::try_from(size.width.0).ok()?;
    let height = u32::try_from(size.height.0).ok()?;
    // gpui's images are BGRA.
    let rgb = (image.as_bytes(0)?.as_chunks::<4>().0.iter())
        .flat_map(|[blue, green, red, _]| [*red, *green, *blue])
        .collect();
    let rgb = image::RgbImage::from_raw(width, height, rgb)?;
    let scale = (f64::from(SPEAKER_SIDE) / f64::from(width.max(height))).min(1.0);
    let side = |pixels: u32| ((f64::from(pixels) * scale).round() as u32).max(1);
    let small = image::imageops::thumbnail(&rgb, side(width), side(height));
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85)
        .encode(
            &small,
            small.width(),
            small.height(),
            image::ExtendedColorType::Rgb8,
        )
        .inspect_err(|err| log::warn!("cover art for a speaker: {err}"))
        .ok()?;
    Some(jpeg.into())
}

#[cfg(test)]
#[path = "tests/cover.rs"]
mod tests;
