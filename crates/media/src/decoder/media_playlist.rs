//! An HLS media playlist: the segments of one version or rendition of a
//! stream, each with its address, its bytes and how long it plays, and the
//! playlist cut to start at one of them.

use url::Url;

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

/// A segment a media playlist lists.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Segment {
    /// Its address, made whole.
    pub url: String,
    /// The bytes of the file at `url` that are the segment, when the
    /// playlist says: where they start, and how many.
    pub range: Option<(u64, u64)>,
    /// How long it plays, in seconds, as the playlist says.
    pub duration: f64,
    /// When it starts, in seconds after the playlist's first segment.
    pub start: f64,
    /// Its tags but its key and map, as written for FFmpeg, and its address.
    lines: Vec<String>,
    /// The `#EXT-X-KEY` tag in force for it, if it is encrypted.
    key: Option<String>,
    /// The `#EXT-X-MAP` tag in force for it.
    map: Option<String>,
    /// How many discontinuities come before it, its own with them.
    discontinuities: u64,
}

impl Segment {
    /// Whether it has no key, so that FFmpeg reads it as it comes.
    pub fn is_clear(&self) -> bool {
        self.key.is_none()
    }

    /// Whether `next` follows on from it in the same file, so that FFmpeg
    /// reads the two as one: neither encrypted, with the same map.
    pub fn is_followed_by(&self, next: &Segment) -> bool {
        let (Some((offset, length)), Some((next_offset, _))) = (self.range, next.range) else {
            return false;
        };
        next.url == self.url
            && next_offset == offset + length
            && self.is_clear()
            && next.is_clear()
            && next.map == self.map
    }
}

/// A media playlist, as it lists its segments.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct MediaPlaylist {
    /// Its tags before its first segment, but its sequence numbers, its key
    /// and its map.
    header: Vec<String>,
    /// The media sequence number of its first segment.
    sequence: u64,
    /// The discontinuity sequence number of its first segment.
    discontinuity: u64,
    pub segments: Vec<Segment>,
    /// It lists every segment of the stream: it is not live.
    pub ended: bool,
}

impl MediaPlaylist {
    /// The playlist `text`, which came from `base`, every address in it
    /// made whole. `None` if it is not a media playlist, if it defines
    /// variables, or if a segment's bytes or address can't be read.
    pub fn parse(text: &str, base: &Url) -> Option<Self> {
        let mut lines = text.lines().map(str::trim);
        if lines.next()?.trim_start_matches('\u{feff}') != "#EXTM3U" {
            return None;
        }
        let mut list = Self {
            header: Vec::new(),
            sequence: 0,
            discontinuity: 0,
            segments: Vec::new(),
            ended: false,
        };
        let mut next = Next::default();
        let (mut key, mut map) = (None, None);
        let mut discontinuities = 0;
        // Where the last segment's bytes end, in its file: where the next
        // one's start, if it names no offset of its own.
        let mut last_end: Option<(String, u64)> = None;
        let mut start = 0.0;
        for line in lines {
            if line.is_empty() {
                continue;
            }
            if let Some(tag) = line.strip_prefix('#') {
                if tag.starts_with("EXT-X-DEFINE") || tag.starts_with("EXT-X-STREAM-INF") {
                    return None;
                }
                if let Some(value) = tag.strip_prefix("EXT-X-MEDIA-SEQUENCE:") {
                    list.sequence = value.parse().ok()?;
                } else if let Some(value) = tag.strip_prefix("EXT-X-DISCONTINUITY-SEQUENCE:") {
                    list.discontinuity = value.parse().ok()?;
                } else if let Some(value) = tag.strip_prefix("EXTINF:") {
                    let length = value.split(',').next().unwrap_or_default().trim();
                    next.duration = Some(length.parse().ok().filter(|d: &f64| d.is_finite())?);
                    next.lines.push(line.to_owned());
                } else if let Some(value) = tag.strip_prefix("EXT-X-BYTERANGE:") {
                    next.range = Some(range(value)?);
                } else if let Some(list) = tag.strip_prefix("EXT-X-KEY:") {
                    key = keyed(list, base)?;
                } else if let Some(list) = tag.strip_prefix("EXT-X-MAP:") {
                    map = Some(format!("#EXT-X-MAP:{}", whole_uri(list, base)?));
                } else if tag == "EXT-X-DISCONTINUITY" {
                    discontinuities += 1;
                    next.lines.push(line.to_owned());
                } else if tag == "EXT-X-ENDLIST" {
                    list.ended = true;
                } else if HEADER.iter().any(|name| tag.starts_with(name)) {
                    list.header.push(line.to_owned());
                } else {
                    next.lines.push(line.to_owned());
                }
                continue;
            }
            let url = base.join(line).ok()?.to_string();
            let duration = next.duration.take()?;
            let range = match next.range.take() {
                None => None,
                Some((length, Some(offset))) => Some((offset, length)),
                Some((length, None)) => {
                    let end = last_end.take().filter(|(file, _)| *file == url)?.1;
                    Some((end, length))
                }
            };
            last_end = range.map(|(offset, length)| (url.clone(), offset + length));
            let mut lines = std::mem::take(&mut next.lines);
            if let Some((offset, length)) = range {
                lines.push(format!("#EXT-X-BYTERANGE:{length}@{offset}"));
            }
            lines.push(url.clone());
            list.segments.push(Segment {
                url,
                range,
                duration,
                start,
                lines,
                key: key.clone(),
                map: map.clone(),
                discontinuities,
            });
            start += duration;
        }
        Some(list)
    }

    /// The playlist as FFmpeg reads it, from segment `first` on: each
    /// segment keeps its sequence number, its key and its map.
    pub fn cut(&self, first: usize) -> String {
        let mut text = String::from("#EXTM3U\n");
        for line in &self.header {
            text.push_str(line);
            text.push('\n');
        }
        let sequence = self.sequence + first as u64;
        text.push_str(&format!("#EXT-X-MEDIA-SEQUENCE:{sequence}\n"));
        let discontinuity = self.discontinuity
            + self
                .segments
                .get(first)
                .map_or(0, |segment| segment.discontinuities);
        if discontinuity > 0 {
            text.push_str(&format!("#EXT-X-DISCONTINUITY-SEQUENCE:{discontinuity}\n"));
        }
        let (mut key, mut map) = (None, None);
        for (at, segment) in self.segments.iter().enumerate().skip(first) {
            if segment.key != key {
                let none = "#EXT-X-KEY:METHOD=NONE".to_owned();
                if segment.key.is_some() || at > first {
                    text.push_str(segment.key.as_ref().unwrap_or(&none));
                    text.push('\n');
                }
                key.clone_from(&segment.key);
            }
            if segment.map != map {
                if let Some(line) = &segment.map {
                    text.push_str(line);
                    text.push('\n');
                }
                map.clone_from(&segment.map);
            }
            for line in &segment.lines {
                // Counted in the discontinuity sequence above.
                if at == first && line == "#EXT-X-DISCONTINUITY" {
                    continue;
                }
                text.push_str(line);
                text.push('\n');
            }
        }
        if self.ended {
            text.push_str("#EXT-X-ENDLIST\n");
        }
        text
    }

    /// The segment at `url` whose bytes start at `offset`, if FFmpeg says
    /// where they start, else the one at `url` alone.
    pub fn find(&self, url: &str, offset: Option<u64>) -> Option<usize> {
        self.segments.iter().position(|segment| {
            segment.url == url && segment.range.map(|(start, _)| start) == offset
        })
    }

    /// The segment playing at `seconds` after the first starts: the first
    /// before, the last after.
    pub fn at(&self, seconds: f64) -> usize {
        self.segments
            .iter()
            .rposition(|segment| segment.start <= seconds)
            .unwrap_or(0)
    }

    /// Segment `at` of `from`, another version's playlist, as a segment of
    /// this one: the same, as versions are cut alike, or else the one
    /// playing when it starts; the last past either's end.
    pub fn segment_like(&self, from: &MediaPlaylist, at: usize) -> usize {
        let last = self.segments.len().saturating_sub(1);
        if from.segments.len() == self.segments.len() {
            return at.min(last);
        }
        (from.segments.get(at)).map_or(last, |segment| self.at(segment.start))
    }
}

/// What a playlist says of the segment it is listing.
#[derive(Default)]
struct Next {
    duration: Option<f64>,
    /// Its length, and its offset if it says.
    range: Option<(u64, Option<u64>)>,
    lines: Vec<String>,
}

/// An `#EXT-X-BYTERANGE`'s `length[@offset]`.
fn range(value: &str) -> Option<(u64, Option<u64>)> {
    let value = value.trim().trim_matches('"');
    match value.split_once('@') {
        Some((length, offset)) => Some((length.parse().ok()?, Some(offset.parse().ok()?))),
        None => Some((value.parse().ok()?, None)),
    }
}

/// An `#EXT-X-KEY` tag with the attributes `list`, its key's address made
/// whole: `Some(None)` for a key of none, `None` if it can't be read.
fn keyed(list: &str, base: &Url) -> Option<Option<String>> {
    if list.split(',').any(|a| a.trim() == "METHOD=NONE") {
        return Some(None);
    }
    Some(Some(format!("#EXT-X-KEY:{}", whole_uri(list, base)?)))
}

/// The attributes `list` with the address in their `URI` made whole.
fn whole_uri(list: &str, base: &Url) -> Option<String> {
    let Some(at) = list.find("URI=\"") else {
        return Some(list.to_owned());
    };
    let start = at + "URI=\"".len();
    let length = list[start..].find('"')?;
    let uri = base.join(&list[start..start + length]).ok()?;
    Some(format!(
        "{}{}{}",
        &list[..start],
        uri,
        &list[start + length..]
    ))
}

#[cfg(test)]
#[path = "tests/media_playlist.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/media_playlist_properties.rs"]
mod properties;
