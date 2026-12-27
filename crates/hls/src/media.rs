//! Media playlists, as defined in RFC 8216, section 4.3.3.
//!
//! A media playlist lists the segments of one variant or rendition. For each
//! segment, it gives the address, the duration and sometimes a range of bytes.

use std::sync::Arc;

use url::Url;

use crate::variables::Replaced;
use crate::{Attributes, Error, Variables, join, lines};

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

/// A parsed media playlist.
///
/// References to variables are already replaced with their values, and all
/// addresses are absolute.
///
/// Many methods identify a segment by its index in
/// [`segments`](Self::segments). A segment also has a sequence number, which
/// stays the same each time that a live playlist is read again.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaPlaylist {
    /// The tags that apply to the whole playlist, as written. The sequence
    /// numbers and the end marker are not included, because they have fields
    /// of their own.
    pub tags: Vec<String>,
    /// The longest duration that a segment can have, in seconds, according to
    /// the playlist.
    pub target_duration: Option<f64>,
    /// The sequence number of the first segment.
    pub sequence: u64,
    /// The discontinuity sequence number of the first segment.
    pub discontinuity_sequence: u64,
    /// The segments, in the order that they play.
    pub segments: Vec<Segment>,
    /// Whether the playlist lists all segments up to the end of the stream. It
    /// is `false` for a live stream.
    pub ended: bool,
    /// The position where playback starts, if the playlist sets one.
    pub start: Option<Start>,
}

/// The position where playback starts, described by an `EXT-X-START` tag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    /// The position in seconds. A positive value counts from the start of the
    /// playlist, and a negative value counts back from its end.
    pub offset: f64,
    /// Whether to start at exactly this position. If it is `false`, playback
    /// starts at the beginning of the segment that contains the position.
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

/// One segment of a media playlist.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    /// The absolute address of the file that contains the segment.
    pub url: Url,
    /// The sequence number of the segment.
    pub sequence: u64,
    /// The part of the file that is the segment, as an offset and a length in
    /// bytes. It is `None` when the segment is the whole file.
    pub range: Option<(u64, u64)>,
    /// The duration in seconds, according to the playlist.
    pub duration: f64,
    /// The time when the segment starts, in seconds.
    ///
    /// The time counts from the first segment of the playlist. After a call to
    /// [`MediaPlaylist::align_to`], it counts on the timeline of the earlier
    /// playlist instead.
    pub start: f64,
    /// The tags that apply to this segment, as written, with its `#EXTINF`
    /// tag. The key, the initialization section and the byte range are not
    /// included, because they have fields of their own.
    pub tags: Vec<String>,
    /// The key that decrypts the segment. It is `None` when the segment is not
    /// encrypted. Segments that use the same key tag share one value.
    pub key: Option<Arc<Key>>,
    /// The initialization section that a player must read before the segment,
    /// if there is one. Segments that use the same tag share one value.
    pub map: Option<Arc<Map>>,
    /// The number of discontinuities in the playlist up to and including this
    /// segment. A discontinuity is a point where the format or the timestamps
    /// change.
    pub discontinuities: u64,
}

impl Segment {
    /// Returns `true` if the segment is not encrypted.
    pub fn is_clear(&self) -> bool {
        self.key.is_none()
    }

    /// Returns `true` if `next` comes directly after this segment in the same
    /// file, so that one request can read both.
    ///
    /// Both segments must be unencrypted and must use the same initialization
    /// section.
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

/// The encryption key of one or more segments, described by an `EXT-X-KEY`
/// tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    /// The attributes of the tag. The address of the key is absolute.
    pub attributes: Attributes,
}

impl Key {
    /// Returns the full `#EXT-X-KEY` tag, with an absolute address.
    pub fn tag(&self) -> String {
        format!("#EXT-X-KEY:{}", self.attributes)
    }
}

/// A media initialization section, described by an `EXT-X-MAP` tag.
///
/// It holds the headers that a player needs before it can read the segments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Map {
    /// The absolute address of the file that contains the section.
    pub url: Url,
    /// The part of the file that is the section, as an offset and a length in
    /// bytes. It is `None` when the section is the whole file.
    pub range: Option<(u64, u64)>,
    /// The attributes of the tag. The address of the section is absolute.
    pub attributes: Attributes,
}

impl Map {
    /// Returns the full `#EXT-X-MAP` tag, with an absolute address.
    pub fn tag(&self) -> String {
        format!("#EXT-X-MAP:{}", self.attributes)
    }
}

/// What the tags before a segment's address say of it.
#[derive(Default)]
struct Next {
    /// The duration of the segment, and the `#EXTINF` tag that gives it.
    duration: Option<(f64, String)>,
    /// The length in bytes, and the offset if the `EXT-X-BYTERANGE` tag has
    /// one.
    range: Option<(u64, Option<u64>)>,
    tags: Vec<String>,
}

impl MediaPlaylist {
    /// Parses the media playlist `text`, which came from `url`.
    ///
    /// Relative addresses are resolved against `url`. References to variables
    /// are replaced with their values. Pass the
    /// [`variables`](crate::Master::variables) of the master playlist as
    /// `imported`, because the media playlist can import them.
    ///
    /// # Errors
    ///
    /// Returns an error in these cases:
    ///
    /// - [`Error::NotAPlaylist`]: the text does not start with `#EXTM3U`.
    /// - [`Error::NotMedia`]: the text is a master playlist.
    /// - [`Error::BadTag`] or [`Error::BadSegment`]: a tag or a segment cannot
    ///   be read.
    /// - [`Error::BadUri`]: an address is not valid.
    /// - [`Error::BadDefine`], [`Error::Undefined`] or [`Error::TooLong`]: a
    ///   variable is not valid.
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

    /// Returns the total duration of the listed segments, in seconds.
    pub fn duration(&self) -> f64 {
        self.segments.iter().map(|segment| segment.duration).sum()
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
