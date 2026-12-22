//! A media playlist (RFC 8216, 4.3.3): the segments of one variant or
//! rendition of a stream, each with its address, its bytes and how long it
//! plays.

use std::sync::Arc;

use url::Url;

use crate::variables::Replaced;
use crate::{Attributes, Error, Master, Variables, join, lines};

/// The tags that say what the whole playlist is, rather than what one
/// segment is.
const HEADER: [&str; 9] = [
    "EXT-X-VERSION:",
    "EXT-X-TARGETDURATION:",
    "EXT-X-PLAYLIST-TYPE:",
    "EXT-X-INDEPENDENT-SEGMENTS",
    "EXT-X-START:",
    "EXT-X-ALLOW-CACHE:",
    "EXT-X-I-FRAMES-ONLY",
    "EXT-X-SERVER-CONTROL:",
    "EXT-X-PART-INF:",
];

/// A media playlist, its variables replaced.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaPlaylist {
    /// Its tags that say what it is as a whole, as written: but its
    /// sequence numbers and its end.
    pub tags: Vec<String>,
    /// The longest a segment plays, in seconds, as it says.
    pub target_duration: Option<f64>,
    /// The media sequence number of its first segment.
    pub sequence: u64,
    /// The discontinuity sequence number of its first segment.
    pub discontinuity_sequence: u64,
    pub segments: Vec<Segment>,
    /// It lists every segment of the stream: it is not live.
    pub ended: bool,
    /// Where it says to start playing.
    pub start: Option<Start>,
}

/// Where a playlist says to start playing, as `EXT-X-START` says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    /// In seconds from its start, or from its end where negative.
    pub offset: f64,
    /// Whether to start there exactly, rather than at the start of the
    /// segment playing there.
    pub precise: bool,
}

impl Start {
    /// What `EXT-X-START` with the attributes `list` says: none without a
    /// time offset that is a number, as FFmpeg ignores such a tag.
    pub(crate) fn parse(list: &str) -> Option<Self> {
        let attributes = Attributes::parse(list);
        let offset = attributes.get("TIME-OFFSET")?.trim().parse().ok();
        Some(Self {
            offset: offset.filter(|offset: &f64| offset.is_finite())?,
            precise: attributes.get("PRECISE") == Some("YES"),
        })
    }
}

/// A segment a media playlist lists.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    /// Its address, made whole.
    pub url: Url,
    /// Its media sequence number.
    pub sequence: u64,
    /// The bytes of the file at `url` that are the segment, when the
    /// playlist says: where they start, and how many.
    pub range: Option<(u64, u64)>,
    /// How long it plays, in seconds, as the playlist says.
    pub duration: f64,
    /// When it starts, in seconds after the playlist's first segment, or
    /// on the timeline of a live stream's playlist read before (`place`).
    pub start: f64,
    /// Its tags but its key, its map and its bytes, as written:
    /// `#EXTINF` among them.
    pub tags: Vec<String>,
    /// The key it is encrypted with, if it is: one for all that a tag
    /// names it for.
    pub key: Option<Arc<Key>>,
    /// The segment it follows on from, its media initialization section:
    /// one for all that a tag names it for.
    pub map: Option<Arc<Map>>,
    /// How many discontinuities come before it, its own with them.
    pub discontinuities: u64,
}

impl Segment {
    /// Whether it has no key, so that it is read as it comes.
    pub fn is_clear(&self) -> bool {
        self.key.is_none()
    }

    /// Whether `next` follows on from it in the same file, so that the two
    /// read as one: neither encrypted, with the same map.
    pub fn is_followed_by(&self, next: &Segment) -> bool {
        let (Some((offset, length)), Some((next_offset, _))) = (self.range, next.range) else {
            return false;
        };
        next.url == self.url
            && next_offset == offset.saturating_add(length)
            && self.is_clear()
            && next.is_clear()
            && next.map == self.map
    }
}

/// The key segments are encrypted with, as `EXT-X-KEY` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    /// Its tag's attributes, its address made whole.
    pub attributes: Attributes,
}

impl Key {
    /// `AES-128`, `SAMPLE-AES` or another.
    pub fn method(&self) -> &str {
        self.attributes.get("METHOD").unwrap_or_default()
    }

    /// Its tag, as written, its address made whole.
    pub fn tag(&self) -> String {
        format!("#EXT-X-KEY:{}", self.attributes)
    }
}

/// The media initialization section segments follow on from, as
/// `EXT-X-MAP` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Map {
    /// Its address, made whole.
    pub url: Url,
    /// The bytes of the file at `url` that it is, when it says: where they
    /// start, and how many.
    pub range: Option<(u64, u64)>,
    /// Its tag's attributes, its address made whole.
    pub attributes: Attributes,
}

impl Map {
    /// Its tag, as written, its address made whole.
    pub fn tag(&self) -> String {
        format!("#EXT-X-MAP:{}", self.attributes)
    }
}

/// What the tags before a segment's address say of it.
#[derive(Default)]
struct Next {
    /// How long it plays, and the `#EXTINF` tag that says so.
    duration: Option<(f64, String)>,
    /// How many bytes, and from where, if `EXT-X-BYTERANGE` says.
    range: Option<(u64, Option<u64>)>,
    tags: Vec<String>,
}

impl MediaPlaylist {
    /// The media playlist `text`, which came from `url`, every address in
    /// it made whole, its variables replaced: those it imports from
    /// `imported`, its master's.
    pub fn parse(text: &str, url: &Url, imported: Option<&Variables>) -> Result<Self, Error> {
        let mut lines = lines(text);
        if lines.next() != Some("#EXTM3U") {
            return Err(Error::NotAPlaylist);
        }
        let mut list = Self {
            tags: Vec::new(),
            target_duration: None,
            sequence: 0,
            discontinuity_sequence: 0,
            segments: Vec::new(),
            ended: false,
            start: None,
        };
        let mut variables = Variables::default();
        let mut replaced = Replaced::default();
        let mut next = Next::default();
        let (mut key, mut map) = (None, None);
        let mut discontinuities = 0;
        // Where the last segment's bytes end, in its file: where the next
        // one's start, if it names no offset of its own.
        let mut last_end: Option<(Url, u64)> = None;
        let mut start = 0.0;
        for line in lines {
            if let Some(list) = line.strip_prefix("#EXT-X-DEFINE:") {
                variables.define(list, url, imported)?;
                continue;
            }
            let line = variables.replace(line, &mut replaced)?;
            let bad = || Error::BadTag(line.to_string());
            if let Some(tag) = line.strip_prefix('#') {
                if tag.starts_with("EXT-X-STREAM-INF:") {
                    return Err(Error::NotMedia);
                }
                if let Some(value) = tag.strip_prefix("EXT-X-MEDIA-SEQUENCE:") {
                    list.sequence = value.trim().parse().map_err(|_| bad())?;
                } else if let Some(value) = tag.strip_prefix("EXT-X-DISCONTINUITY-SEQUENCE:") {
                    list.discontinuity_sequence = value.trim().parse().map_err(|_| bad())?;
                } else if let Some(value) = tag.strip_prefix("EXTINF:") {
                    let length = value.split(',').next().unwrap_or_default().trim();
                    let duration = (length.parse().ok())
                        .filter(|length: &f64| length.is_finite() && *length >= 0.0)
                        .ok_or_else(|| Error::BadSegment(line.to_string()))?;
                    next.duration = Some((duration, line.to_string()));
                    next.tags.push(line.to_string());
                } else if let Some(value) = tag.strip_prefix("EXT-X-BYTERANGE:") {
                    next.range = Some(range(value).ok_or_else(bad)?);
                } else if let Some(list) = tag.strip_prefix("EXT-X-KEY:") {
                    key = keyed(Attributes::parse(list), url).ok_or_else(bad)?;
                } else if let Some(list) = tag.strip_prefix("EXT-X-MAP:") {
                    map = Some(mapped(Attributes::parse(list), url).ok_or_else(bad)?);
                } else if tag == "EXT-X-DISCONTINUITY" {
                    discontinuities += 1;
                    next.tags.push(line.to_string());
                } else if tag == "EXT-X-ENDLIST" {
                    list.ended = true;
                } else if HEADER.iter().any(|name| tag.starts_with(name)) {
                    if let Some(value) = tag.strip_prefix("EXT-X-TARGETDURATION:") {
                        list.target_duration = value.trim().parse().ok();
                    } else if let Some(value) = tag.strip_prefix("EXT-X-START:") {
                        list.start = Start::parse(value);
                    }
                    list.tags.push(line.to_string());
                } else if tag.starts_with("EXT") {
                    next.tags.push(line.to_string());
                }
                continue;
            }
            let segment = join(url, &line)?;
            let (duration, _) =
                (next.duration.take()).ok_or_else(|| Error::BadSegment(line.to_string()))?;
            let range = match next.range.take() {
                None => None,
                Some((length, Some(offset))) => Some((offset, length)),
                Some((length, None)) => {
                    let end = last_end.take().filter(|(file, _)| *file == segment);
                    Some((
                        end.ok_or_else(|| Error::BadSegment(line.to_string()))?.1,
                        length,
                    ))
                }
            };
            last_end =
                range.map(|(offset, length)| (segment.clone(), offset.saturating_add(length)));
            list.segments.push(Segment {
                sequence: list.sequence.saturating_add(list.segments.len() as u64),
                url: segment,
                range,
                duration,
                start,
                tags: std::mem::take(&mut next.tags),
                key: key.clone(),
                map: map.clone(),
                discontinuities,
            });
            start += duration;
        }
        // A length with no segment after it.
        if let Some((_, tag)) = next.duration {
            return Err(Error::BadSegment(tag));
        }
        Ok(list)
    }

    /// How long what it lists plays, in seconds.
    pub fn duration(&self) -> f64 {
        self.segments.iter().map(|segment| segment.duration).sum()
    }

    /// Where it says to start playing, as listed by `master`: where the
    /// master playlist says, as that applies to each of its media
    /// playlists, else where it says itself (RFC 8216, 4.3.5.2).
    pub fn start_offset(&self, master: Option<&Master>) -> Option<Start> {
        master.and_then(|master| master.start).or(self.start)
    }
}

/// An `EXT-X-BYTERANGE` value, `<length>[@<offset>]`.
fn range(value: &str) -> Option<(u64, Option<u64>)> {
    match value.trim().split_once('@') {
        Some((length, offset)) => Some((length.parse().ok()?, Some(offset.parse().ok()?))),
        None => Some((value.trim().parse().ok()?, None)),
    }
}

/// The key `attributes` names, its address, if it has one, made whole
/// against `url`: none if it says segments are not encrypted. `None` if
/// it names no method, or its address is not one.
fn keyed(mut attributes: Attributes, url: &Url) -> Option<Option<Arc<Key>>> {
    if attributes.get("METHOD")? == "NONE" {
        return Some(None);
    }
    if let Some(uri) = attributes.get("URI") {
        let whole = url.join(uri).ok()?;
        attributes.set_quoted("URI", whole.as_str());
    }
    Some(Some(Arc::new(Key { attributes })))
}

/// The map `attributes` names, its address made whole against `url`.
fn mapped(mut attributes: Attributes, url: &Url) -> Option<Arc<Map>> {
    let whole = url.join(attributes.get("URI")?).ok()?;
    let range = match attributes.get("BYTERANGE") {
        None => None,
        Some(value) => match range(value)? {
            (length, Some(offset)) => Some((offset, length)),
            (length, None) => Some((0, length)),
        },
    };
    attributes.set_quoted("URI", whole.as_str());
    Some(Arc::new(Map {
        url: whole,
        range,
        attributes,
    }))
}

#[cfg(test)]
#[path = "tests/media.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/media_properties.rs"]
mod properties;
