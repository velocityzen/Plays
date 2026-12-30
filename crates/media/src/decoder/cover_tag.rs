//! Cover art in the tags of an MP4 file that FFmpeg does not read.
//!
//! A `covr` tag gives the format of its picture. FFmpeg reads the picture only
//! if this format is JPEG, PNG or BMP, but many files give no format. This
//! module reads the picture itself and recognizes the format from its first
//! bytes. The result comes before a cover file beside the sound file
//! (`cover_file`).
//!
//! Only the metadata of the file is read. The media data is skipped.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use ffmpeg::{Packet, codec, frame};
use ffmpeg_next as ffmpeg;
use gpui::RenderImage;
use subtitles::mp4::{each_box, read_span};

use super::convert::convert;
use super::shared::Found;
use crate::picture::Look;

/// The most of a picture read; a cover is a few megabytes at most.
pub(super) const MAX_PICTURE_BYTES: u64 = 32 * 1024 * 1024;

/// Whether FFmpeg's format `name` is MP4's, whose tags `read` reads.
pub(super) fn is_mp4(name: &str) -> bool {
    name.split(',').any(|name| name == "mp4")
}

/// The cover in the tags of the MP4 file at `path`, scaled down to
/// `max_short_side` and converted as `look` says, and as the tag holds it;
/// none if it holds none `read` finds.
pub(super) fn open(path: &Path, max_short_side: Option<u32>, look: Look) -> Option<Result<Found>> {
    let (codec, picture) = read(&mut File::open(path).ok()?)?;
    let image = decode(codec, &picture, max_short_side, look);
    Some(image.map(|image| Found {
        image,
        coded: picture.into(),
    }))
}

/// The picture in the MP4 file `file`'s tags: the first in a `covr` tag
/// whose first bytes say it's JPEG, PNG or BMP, and no longer than `MOST`,
/// with what decodes it.
pub(super) fn read(file: &mut (impl Read + Seek)) -> Option<(codec::Id, Vec<u8>)> {
    let end = file.seek(SeekFrom::End(0)).ok()?;
    let mut found = None;
    each_box(file, (0, end), &mut |file, kind, span| {
        if found.is_none() && kind == *b"moov" {
            found = within(file, span, &mut |file, kind, span| match &kind {
                b"udta" => within(file, span, &mut |file, kind, span| {
                    (kind == *b"meta")
                        .then(|| in_metadata(file, span))
                        .flatten()
                }),
                b"meta" => in_metadata(file, span),
                _ => None,
            });
        }
    });
    found
}

/// The first of the boxes from `span` that `each` finds a picture in.
fn within<F: Read + Seek>(
    file: &mut F,
    span: (u64, u64),
    each: &mut impl FnMut(&mut F, [u8; 4], (u64, u64)) -> Option<(codec::Id, Vec<u8>)>,
) -> Option<(codec::Id, Vec<u8>)> {
    let mut found = None;
    each_box(file, span, &mut |file, kind, span| {
        if found.is_none() {
            found = each(file, kind, span);
        }
    });
    found
}

/// The picture in the tags of a `meta` box, from `span`. As MP4 has it,
/// a version and flags come before its boxes; as QuickTime has it, they
/// don't, and its handler's box comes first.
fn in_metadata<F: Read + Seek>(
    file: &mut F,
    (start, end): (u64, u64),
) -> Option<(codec::Id, Vec<u8>)> {
    let mut first = [0; 8];
    let first = read_span(file, (start, end), &mut first)?;
    let boxes = if first.get(4..) == Some(&b"hdlr"[..]) {
        start
    } else {
        start + 4
    };
    within(file, (boxes, end), &mut |file, kind, span| {
        (kind == *b"ilst")
            .then(|| {
                within(file, span, &mut |file, kind, span| {
                    (kind == *b"covr")
                        .then(|| within(file, span, &mut picture))
                        .flatten()
                })
            })
            .flatten()
    })
}

/// The picture in a `data` box from `span`, past its type and locale,
/// if its first bytes say what it is and it's no longer than `MOST`.
fn picture<F: Read + Seek>(
    file: &mut F,
    kind: [u8; 4],
    (start, end): (u64, u64),
) -> Option<(codec::Id, Vec<u8>)> {
    if kind != *b"data" {
        return None;
    }
    let start = start.checked_add(8)?;
    let mut first = [0; 8];
    let codec = codec_of(read_span(file, (start, end), &mut first)?)?;
    let length = end
        .checked_sub(start)
        .filter(|length| *length <= MAX_PICTURE_BYTES)?;
    let mut picture = vec![0; usize::try_from(length).ok()?];
    read_span(file, (start, end), &mut picture)?;
    Some((codec, picture))
}

/// What decodes a picture starting with `bytes`: JPEG's, PNG's or BMP's,
/// those a `covr` tag can say it holds.
pub(super) fn codec_of(bytes: &[u8]) -> Option<codec::Id> {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(codec::Id::MJPEG)
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(codec::Id::PNG)
    } else if bytes.starts_with(b"BM") {
        Some(codec::Id::BMP)
    } else {
        None
    }
}

/// `picture`, decoded by `codec`'s decoder, scaled down to `max_short_side`
/// and converted as `look` says.
fn decode(
    codec: codec::Id,
    picture: &[u8],
    max_short_side: Option<u32>,
    look: Look,
) -> Result<Arc<RenderImage>> {
    let mut decoder = codec::context::Context::new()
        .decoder()
        .open_as(codec)
        .and_then(|decoder| decoder.video())
        .with_context(|| format!("opening the {} decoder", codec.name()))?;
    decoder
        .send_packet(&Packet::copy(picture))
        .context("decoding it")?;
    decoder.send_eof().context("decoding it")?;
    let mut decoded = frame::Video::empty();
    decoder.receive_frame(&mut decoded).context("decoding it")?;
    convert(&mut None, max_short_side, &decoded, look)
}

#[cfg(test)]
#[path = "tests/cover_tag.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/cover_tag_properties.rs"]
mod properties;

#[cfg(test)]
#[path = "tests/cover_tag_samples.rs"]
mod samples;
