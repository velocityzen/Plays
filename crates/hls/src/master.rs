//! A master playlist (RFC 8216, 4.3.4): the variants of a stream, each a
//! media playlist, and the renditions they play with.

use url::Url;

use crate::variables::Replaced;
use crate::{Attributes, Error, Start, Variables, join, lines};

/// How a variant's `CODECS` names each sound codec, before the first dot.
const SOUND_CODECS: [&str; 9] = [
    "mp4a", "ac-3", "ec-3", "ac-4", "opus", "flac", "alac", "mha1", "mhm1",
];

/// The kinds of rendition a variant names a group of.
const GROUPS: [&str; 4] = ["AUDIO", "VIDEO", "SUBTITLES", "CLOSED-CAPTIONS"];

/// A master playlist, its variables replaced.
#[derive(Clone, Debug, PartialEq)]
pub struct Master {
    /// In the order it lists them.
    pub variants: Vec<Variant>,
    pub renditions: Vec<Rendition>,
    /// Its other tags, as written: what it says of every variant.
    pub tags: Vec<String>,
    /// What it defines, for its media playlists to import.
    pub variables: Variables,
    /// Where it says each of its media playlists starts playing.
    pub start: Option<Start>,
}

/// A variant: one version of the stream, as `EXT-X-STREAM-INF` says.
#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
    /// Its media playlist.
    pub url: Url,
    /// Its tag's attributes, as written.
    pub attributes: Attributes,
    /// Where it is listed, counting the variants and renditions before
    /// it, as FFmpeg numbers their streams.
    pub listed: usize,
}

impl Variant {
    /// Its peak bits a second, as it says.
    pub fn bandwidth(&self) -> Option<u64> {
        self.attributes.get("BANDWIDTH")?.parse().ok()
    }

    /// The codecs it says it has, each as named.
    pub fn codecs(&self) -> Vec<&str> {
        let codecs = self.attributes.get("CODECS").unwrap_or_default();
        codecs
            .split(',')
            .map(str::trim)
            .filter(|codec| !codec.is_empty())
            .collect()
    }

    /// Its picture's width and height, as it says.
    pub fn resolution(&self) -> Option<(u32, u32)> {
        let (width, height) = self.attributes.get("RESOLUTION")?.split_once('x')?;
        Some((width.parse().ok()?, height.parse().ok()?))
    }

    /// The shorter side of its picture, as it says.
    pub fn short_side(&self) -> Option<u32> {
        self.resolution().map(|(width, height)| width.min(height))
    }

    /// Its frames a second, as it says.
    pub fn frame_rate(&self) -> Option<f64> {
        self.attributes.get("FRAME-RATE")?.parse().ok()
    }

    /// `SDR`, `PQ` or `HLG`, as it says.
    pub fn video_range(&self) -> Option<&str> {
        self.attributes.get("VIDEO-RANGE")
    }

    /// The group of renditions of `kind` it plays with: of `AUDIO`,
    /// `VIDEO`, `SUBTITLES` or `CLOSED-CAPTIONS`.
    pub fn group(&self, kind: &str) -> Option<&str> {
        self.attributes.get(kind)
    }

    /// Whether it has sound and no picture, as its size and codecs say.
    pub fn is_sound_only(&self) -> bool {
        let codecs = self.codecs();
        self.resolution().is_none() && !codecs.is_empty() && codecs.into_iter().all(is_sound)
    }

    /// Whether it plays as `other` does, so that one may follow the other:
    /// with codecs of the same kinds, as far as both say, and the same
    /// groups of renditions.
    pub fn plays_as(&self, other: &Variant) -> bool {
        let kinds = |variant: &Variant| {
            variant.attributes.get("CODECS").map(|_| {
                let codecs = variant.codecs().into_iter();
                let mut kinds: Vec<String> = codecs
                    .map(|codec| kind(codec).to_ascii_lowercase())
                    .collect();
                kinds.sort();
                kinds
            })
        };
        kinds(self) == kinds(other)
            && GROUPS
                .iter()
                .all(|kind| self.group(kind) == other.group(kind))
    }

    /// Whether it plays with `rendition`: one in a group it names.
    pub fn plays_with(&self, rendition: &Rendition) -> bool {
        let (Some(kind), Some(group)) = (rendition.kind(), rendition.group()) else {
            return false;
        };
        self.group(kind) == Some(group)
    }
}

/// A rendition, as `EXT-X-MEDIA` says: sound, a picture, subtitles or
/// captions that variants play with.
#[derive(Clone, Debug, PartialEq)]
pub struct Rendition {
    /// Its media playlist, if it has one of its own.
    pub url: Option<Url>,
    /// Its tag's attributes, as written.
    pub attributes: Attributes,
    /// Where it is listed, counting the variants and renditions before
    /// it, as FFmpeg numbers their streams.
    pub listed: usize,
}

impl Rendition {
    /// `AUDIO`, `VIDEO`, `SUBTITLES` or `CLOSED-CAPTIONS`.
    pub fn kind(&self) -> Option<&str> {
        self.attributes.get("TYPE")
    }

    /// The group it is in.
    pub fn group(&self) -> Option<&str> {
        self.attributes.get("GROUP-ID")
    }

    pub fn name(&self) -> Option<&str> {
        self.attributes.get("NAME")
    }

    pub fn language(&self) -> Option<&str> {
        self.attributes.get("LANGUAGE")
    }
}

/// Whether `text` is a master playlist, as it lists variants, rather than
/// a media one.
pub fn is_master(text: &str) -> bool {
    lines(text).any(|line| line.starts_with("#EXT-X-STREAM-INF:"))
}

impl Master {
    /// The master playlist `text`, which came from `url`, every address in
    /// it made whole, its variables replaced. A variant's address is the
    /// next line after its tag that is not one.
    pub fn parse(text: &str, url: &Url) -> Result<Self, Error> {
        let mut lines = lines(text);
        if lines.next() != Some("#EXTM3U") {
            return Err(Error::NotAPlaylist);
        }
        let mut master = Master {
            variants: Vec::new(),
            renditions: Vec::new(),
            tags: Vec::new(),
            variables: Variables::default(),
            start: None,
        };
        // A variant's tag, till the line naming its playlist.
        let mut variant: Option<(String, Attributes)> = None;
        let mut replaced = Replaced::default();
        for line in lines {
            if let Some(list) = line.strip_prefix("#EXT-X-DEFINE:") {
                master.variables.define(list, url, None)?;
                continue;
            }
            let line = master.variables.replace(line, &mut replaced)?;
            if let Some(list) = line.strip_prefix("#EXT-X-STREAM-INF:") {
                if let Some((tag, _)) = variant {
                    return Err(Error::BadTag(tag));
                }
                variant = Some((line.to_string(), Attributes::parse(list)));
            } else if let Some(list) = line.strip_prefix("#EXT-X-MEDIA:") {
                let attributes = Attributes::parse(list);
                let url = attributes
                    .get("URI")
                    .map(|uri| join(url, uri))
                    .transpose()?;
                let listed = master.variants.len() + master.renditions.len();
                master.renditions.push(Rendition {
                    url,
                    attributes,
                    listed,
                });
            } else if line.starts_with("#EXT-X-I-FRAME-STREAM-INF:") {
                // Pictures alone, to seek through: not a variant to play.
            } else if line.starts_with("#EXT") {
                if let Some(list) = line.strip_prefix("#EXT-X-START:") {
                    master.start = Start::parse(list);
                }
                master.tags.push(line.into_owned());
            } else if line.starts_with('#') {
                // A comment.
            } else if let Some((_, attributes)) = variant.take() {
                let url = join(url, &line)?;
                let listed = master.variants.len() + master.renditions.len();
                master.variants.push(Variant {
                    url,
                    attributes,
                    listed,
                });
            }
        }
        if let Some((tag, _)) = variant {
            return Err(Error::BadTag(tag));
        }
        if master.variants.is_empty() {
            return Err(Error::NoVariant);
        }
        Ok(master)
    }
}

/// What kind of codec `codec` is, as named before its first dot.
fn kind(codec: &str) -> &str {
    codec.split('.').next().unwrap_or_default()
}

/// Whether `codec`, as `CODECS` names it, is a sound codec.
fn is_sound(codec: &str) -> bool {
    let kind = kind(codec);
    SOUND_CODECS
        .iter()
        .any(|sound| kind.eq_ignore_ascii_case(sound))
}

#[cfg(test)]
#[path = "tests/master.rs"]
mod tests;
