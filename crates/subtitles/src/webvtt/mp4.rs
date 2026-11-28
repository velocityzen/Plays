//! WebVTT in MP4 (`wvtt`, ISO/IEC 14496-30), which FFmpeg demuxes but
//! doesn't name: a track's header in its sample entry's `vttC` box, and
//! each sample's cues in `vttc` boxes, each its identifier (`iden`),
//! settings (`sttg`) and payload (`payl`); a sample of `vtte` shows
//! nothing.

use std::borrow::Cow;

use super::Header;

/// A sample entry's or a sample's code: `wvtt`, as FFmpeg gives it.
pub const TAG: u32 = u32::from_le_bytes(*b"wvtt");

/// A cue of a sample's, each part as it's written, bytes that aren't
/// UTF-8 replaced.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parts<'a> {
    pub identifier: Option<Cow<'a, str>>,
    pub settings: Option<Cow<'a, str>>,
    pub payload: Cow<'a, str>,
}

/// The header of the track whose sample entry holds `boxes` after its
/// own fields: its `vttC` box's STYLE and REGION blocks. FFmpeg keeps
/// none.
pub fn header(boxes: &[u8]) -> Header {
    of_kind(boxes, *b"vttC")
        .and_then(|config| Header::read(config).ok())
        .unwrap_or_default()
}

/// The cues `sample` shows, in order; none where it's an empty one
/// (`vtte`).
pub fn cues(sample: &[u8]) -> impl Iterator<Item = Parts<'_>> {
    boxes(sample)
        .filter(|(kind, _)| kind == b"vttc")
        .filter_map(|(_, cue)| {
            let text = |kind| of_kind(cue, kind).map(String::from_utf8_lossy);
            Some(Parts {
                identifier: text(*b"iden"),
                settings: text(*b"sttg"),
                payload: text(*b"payl")?,
            })
        })
}

/// The content of the first box of `kind` in `bytes`.
fn of_kind(bytes: &[u8], kind: [u8; 4]) -> Option<&[u8]> {
    boxes(bytes)
        .find(|(known, _)| *known == kind)
        .map(|(_, content)| content)
}

/// The boxes `bytes` holds, each its type and content, as far as they're
/// whole.
pub(crate) fn boxes(mut rest: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let (size, after) = rest.split_first_chunk::<4>()?;
        let (kind, after) = after.split_first_chunk::<4>()?;
        let (content, next) = match u32::from_be_bytes(*size) {
            // To the end.
            0 => (after, &[][..]),
            1 => {
                let (size, after) = after.split_first_chunk::<8>()?;
                let size = usize::try_from(u64::from_be_bytes(*size)).ok()?;
                after.split_at_checked(size.checked_sub(16)?)?
            }
            size => after.split_at_checked(usize::try_from(size).ok()?.checked_sub(8)?)?,
        };
        rest = next;
        Some((*kind, content))
    })
}

#[cfg(test)]
#[path = "tests/mp4.rs"]
mod tests;
