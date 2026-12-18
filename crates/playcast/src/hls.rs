//! HLS playlists as a device reads them (RFC 8216): the master playlist's
//! versions of the stream and its subtitles, and a media playlist's
//! segments, with the init segment fMP4 starts with.

use url::Url;

/// A version of the stream, as the master playlist lists it.
#[derive(Clone, PartialEq, Debug)]
pub struct Version {
    /// Its media playlist.
    pub url: Url,
    /// Its peak bits per second.
    pub bandwidth: u64,
    pub codecs: Option<String>,
    pub resolution: Option<(u32, u32)>,
    pub frame_rate: Option<f64>,
    /// `SDR`, `PQ` or `HLG`.
    pub range: Option<String>,
}

/// Subtitles, as the master playlist offers them.
#[derive(Clone, PartialEq, Debug)]
pub struct Subtitles {
    pub url: Url,
    pub name: String,
    pub language: Option<String>,
}

/// A master playlist: its versions, lightest first, and its subtitles.
#[derive(Clone, PartialEq, Debug)]
pub struct Master {
    pub versions: Vec<Version>,
    pub subtitles: Vec<Subtitles>,
}

/// A segment a media playlist lists.
#[derive(Clone, PartialEq, Debug)]
pub struct Segment {
    pub url: Url,
    /// Its number in the stream: the playlist's media sequence and on.
    pub sequence: u64,
    pub duration: f64,
}

/// A media playlist.
#[derive(Clone, PartialEq, Debug)]
pub struct Media {
    /// The init segment fMP4 segments start with.
    pub init: Option<Url>,
    pub segments: Vec<Segment>,
    /// The longest a segment is, in seconds: how often to read it again
    /// while it grows.
    pub target: f64,
    /// Whether it lists the last segment: no more come.
    pub ended: bool,
}

impl Media {
    /// How long what it lists lasts.
    pub fn duration(&self) -> f64 {
        self.segments.iter().map(|segment| segment.duration).sum()
    }
}

/// What's wrong with a playlist.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Error {
    /// It doesn't start `#EXTM3U`.
    NotAPlaylist,
    /// A master playlist with no version in it, or a version with no
    /// bandwidth or URI.
    NoVersion,
    /// A URI that doesn't make a URL.
    BadUri(String),
    /// A segment's `#EXTINF` with no duration, or one with no URI after.
    BadSegment(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAPlaylist => write!(f, "not an HLS playlist"),
            Self::NoVersion => write!(f, "a master playlist with no version to play"),
            Self::BadUri(uri) => write!(f, "a URI that's not a URL: {uri}"),
            Self::BadSegment(line) => write!(f, "a segment that's not one: {line}"),
        }
    }
}

impl std::error::Error for Error {}

/// Whether `text` is a master playlist, which names versions, rather than
/// a media one.
pub fn is_master(text: &str) -> bool {
    lines(text).any(|line| line.starts_with("#EXT-X-STREAM-INF:"))
}

/// The master playlist `text`, read from `base`.
pub fn master(text: &str, base: &Url) -> Result<Master, Error> {
    started(text)?;
    let mut versions = Vec::new();
    let mut subtitles = Vec::new();
    let mut lines = lines(text);
    while let Some(line) = lines.next() {
        if let Some(attributes) = line.strip_prefix("#EXT-X-MEDIA:") {
            let attributes = attributes_of(attributes);
            let get = |name: &str| find(&attributes, name).map(str::to_owned);
            if get("TYPE").as_deref() == Some("SUBTITLES")
                && let Some(uri) = get("URI")
            {
                subtitles.push(Subtitles {
                    url: join(base, &uri)?,
                    name: get("NAME").unwrap_or_default(),
                    language: get("LANGUAGE"),
                });
            }
        } else if let Some(attributes) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let attributes = attributes_of(attributes);
            let get = |name: &str| find(&attributes, name);
            let bandwidth = get("BANDWIDTH").and_then(|value| value.parse().ok());
            let uri = lines.find(|line| !line.starts_with('#'));
            let (Some(bandwidth), Some(uri)) = (bandwidth, uri) else {
                return Err(Error::NoVersion);
            };
            let resolution = get("RESOLUTION").and_then(|value| {
                let (width, height) = value.split_once('x')?;
                Some((width.parse().ok()?, height.parse().ok()?))
            });
            versions.push(Version {
                url: join(base, uri)?,
                bandwidth,
                codecs: get("CODECS").map(str::to_owned),
                resolution,
                frame_rate: get("FRAME-RATE").and_then(|value| value.parse().ok()),
                range: get("VIDEO-RANGE").map(str::to_owned),
            });
        }
    }
    if versions.is_empty() {
        return Err(Error::NoVersion);
    }
    versions.sort_by_key(|version| version.bandwidth);
    Ok(Master {
        versions,
        subtitles,
    })
}

/// The media playlist `text`, read from `base`.
pub fn media(text: &str, base: &Url) -> Result<Media, Error> {
    started(text)?;
    let mut init = None;
    let mut segments = Vec::new();
    let mut sequence = 0;
    let mut target = 0.0;
    let mut ended = false;
    let mut lines = lines(text);
    while let Some(line) = lines.next() {
        if let Some(value) = line.strip_prefix("#EXT-X-TARGETDURATION:") {
            target = value.trim().parse().unwrap_or(0.0);
        } else if let Some(value) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            sequence = value.trim().parse().unwrap_or(0);
        } else if let Some(attributes) = line.strip_prefix("#EXT-X-MAP:") {
            let attributes = attributes_of(attributes);
            if let Some(uri) = find(&attributes, "URI") {
                init = Some(join(base, uri)?);
            }
        } else if line == "#EXT-X-ENDLIST" {
            ended = true;
        } else if let Some(value) = line.strip_prefix("#EXTINF:") {
            let duration = value
                .split(',')
                .next()
                .and_then(|duration| duration.trim().parse::<f64>().ok())
                .filter(|duration| duration.is_finite() && *duration >= 0.0);
            let uri = lines.find(|line| !line.starts_with('#'));
            let (Some(duration), Some(uri)) = (duration, uri) else {
                return Err(Error::BadSegment(line.to_owned()));
            };
            segments.push(Segment {
                url: join(base, uri)?,
                sequence: sequence + segments.len() as u64,
                duration,
            });
        }
    }
    Ok(Media {
        init,
        segments,
        target,
        ended,
    })
}

fn started(text: &str) -> Result<(), Error> {
    match lines(text).next() {
        Some("#EXTM3U") => Ok(()),
        _ => Err(Error::NotAPlaylist),
    }
}

/// Its lines, trimmed, none empty.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(str::trim).filter(|line| !line.is_empty())
}

fn join(base: &Url, uri: &str) -> Result<Url, Error> {
    base.join(uri).map_err(|_| Error::BadUri(uri.to_owned()))
}

/// An attribute list's names and values, quotes taken off: commas in
/// quotes don't part them.
fn attributes_of(list: &str) -> Vec<(&str, &str)> {
    let mut attributes = Vec::new();
    let mut rest = list;
    while !rest.is_empty() {
        let Some((name, after)) = rest.split_once('=') else {
            break;
        };
        let (value, after) = match after.strip_prefix('"') {
            Some(quoted) => match quoted.split_once('"') {
                Some((value, after)) => (value, after),
                None => (quoted, ""),
            },
            None => after.split_once(',').unwrap_or((after, "")),
        };
        attributes.push((name.trim(), value));
        rest = after.trim_start_matches(',').trim_start();
    }
    attributes
}

fn find<'a>(attributes: &[(&str, &'a str)], name: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|(found, _)| *found == name)
        .map(|(_, value)| *value)
}

#[cfg(test)]
#[path = "tests/hls.rs"]
mod tests;
