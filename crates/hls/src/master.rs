//! Master playlists, as defined in RFC 8216, section 4.3.4.
//!
//! A master playlist lists the variants of a stream and the renditions that
//! play with them. Each variant has a media playlist of its own.

use url::Url;

use crate::variables::Replaced;
use crate::{Attributes, Error, Start, Variables, join, lines};

/// How a variant's `CODECS` names each sound codec, before the first dot.
const SOUND_CODECS: [&str; 9] = [
    "mp4a", "ac-3", "ec-3", "ac-4", "opus", "flac", "alac", "mha1", "mhm1",
];

/// The kinds of rendition a variant names a group of.
const GROUPS: [&str; 4] = ["AUDIO", "VIDEO", "SUBTITLES", "CLOSED-CAPTIONS"];

/// A parsed master playlist.
///
/// References to variables are already replaced with their values, and all
/// addresses are absolute.
#[derive(Clone, Debug, PartialEq)]
pub struct Master {
    /// The variants, in the order that the playlist lists them.
    pub variants: Vec<Variant>,
    /// The renditions, in the order that the playlist lists them.
    pub renditions: Vec<Rendition>,
    /// The tags that apply to the whole playlist, as written. Tags that
    /// describe one variant or rendition are not included.
    pub tags: Vec<String>,
    /// The variables that this playlist defines. Pass them to
    /// [`MediaPlaylist::parse`](crate::MediaPlaylist::parse), because a media
    /// playlist can import them.
    pub variables: Variables,
    /// The position where playback starts, if the playlist sets one. It
    /// applies to each of its media playlists.
    pub start: Option<Start>,
}

/// One version of a stream, described by an `EXT-X-STREAM-INF` tag.
///
/// The methods of this type read the attributes of the tag. They return `None`
/// when the tag does not have the attribute, or when its value cannot be read.
#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
    /// The absolute address of the media playlist for this variant.
    pub url: Url,
    /// The attributes of the tag, as written.
    pub attributes: Attributes,
    /// The number of variants and renditions that the playlist lists before
    /// this one. FFmpeg numbers its streams in the same way.
    pub listed: usize,
}

impl Variant {
    /// Returns the peak bitrate, in bits per second.
    pub fn bandwidth(&self) -> Option<u64> {
        self.attributes.get("BANDWIDTH")?.parse().ok()
    }

    /// Returns the codecs that the variant uses, such as `avc1.64001f` and
    /// `mp4a.40.2`.
    ///
    /// The list is empty when the tag names no codecs.
    pub fn codecs(&self) -> Vec<&str> {
        let codecs = self.attributes.get("CODECS").unwrap_or_default();
        codecs
            .split(',')
            .map(str::trim)
            .filter(|codec| !codec.is_empty())
            .collect()
    }

    /// Returns the width and height of the picture, in pixels.
    pub fn resolution(&self) -> Option<(u32, u32)> {
        let (width, height) = self.attributes.get("RESOLUTION")?.split_once('x')?;
        Some((width.parse().ok()?, height.parse().ok()?))
    }

    /// Returns the length of the shorter side of the picture, in pixels.
    pub fn short_side(&self) -> Option<u32> {
        self.resolution().map(|(width, height)| width.min(height))
    }

    /// Returns the frame rate, in frames per second.
    pub fn frame_rate(&self) -> Option<f64> {
        self.attributes.get("FRAME-RATE")?.parse().ok()
    }

    /// Returns the dynamic range of the video: `SDR`, `PQ` or `HLG`.
    pub fn video_range(&self) -> Option<&str> {
        self.attributes.get("VIDEO-RANGE")
    }

    /// Returns the name of the rendition group that this variant uses for
    /// `kind`.
    ///
    /// The `kind` is `AUDIO`, `VIDEO`, `SUBTITLES` or `CLOSED-CAPTIONS`.
    pub fn group(&self, kind: &str) -> Option<&str> {
        self.attributes.get(kind)
    }

    /// Returns `true` if the variant has sound and no picture, according to
    /// its resolution and codecs.
    pub fn is_sound_only(&self) -> bool {
        let codecs = self.codecs();
        self.resolution().is_none() && !codecs.is_empty() && codecs.into_iter().all(is_sound)
    }

    /// Returns `true` if a player can switch between this variant and `other`
    /// during playback.
    ///
    /// Both variants must use the same rendition groups and the same kinds of
    /// codec. The codecs are not compared when one of the variants does not
    /// list them.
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

    /// Returns `true` if `rendition` is in one of the groups that this variant
    /// uses.
    pub fn plays_with(&self, rendition: &Rendition) -> bool {
        let (Some(kind), Some(group)) = (rendition.kind(), rendition.group()) else {
            return false;
        };
        self.group(kind) == Some(group)
    }
}

/// An alternative track that plays with a variant, described by an
/// `EXT-X-MEDIA` tag.
///
/// A rendition is an audio track, a video track, subtitles or closed captions.
#[derive(Clone, Debug, PartialEq)]
pub struct Rendition {
    /// The absolute address of the media playlist for this rendition. It is
    /// `None` when the rendition is part of the variant's own media.
    pub url: Option<Url>,
    /// The attributes of the tag, as written.
    pub attributes: Attributes,
    /// The number of variants and renditions that the playlist lists before
    /// this one. FFmpeg numbers its streams in the same way.
    pub listed: usize,
}

impl Rendition {
    /// Returns the kind of rendition: `AUDIO`, `VIDEO`, `SUBTITLES` or
    /// `CLOSED-CAPTIONS`.
    pub fn kind(&self) -> Option<&str> {
        self.attributes.get("TYPE")
    }

    /// Returns the name of the group that the rendition is in.
    pub fn group(&self) -> Option<&str> {
        self.attributes.get("GROUP-ID")
    }
}

/// Returns `true` if `text` is a master playlist, and `false` if it is a media
/// playlist.
///
/// A playlist is a master playlist when it lists at least one variant. This
/// function does not make sure that the rest of the text is valid.
pub fn is_master(text: &str) -> bool {
    lines(text).any(|line| line.starts_with("#EXT-X-STREAM-INF:"))
}

impl Master {
    /// Parses the master playlist `text`, which came from `url`.
    ///
    /// Relative addresses are resolved against `url`. References to variables
    /// are replaced with their values.
    ///
    /// # Errors
    ///
    /// Returns an error in these cases:
    ///
    /// - [`Error::NotAPlaylist`]: the text does not start with `#EXTM3U`.
    /// - [`Error::NoVariant`]: the playlist lists no variants.
    /// - [`Error::BadTag`]: a variant has no address.
    /// - [`Error::BadUri`]: an address is not valid.
    /// - [`Error::BadDefine`], [`Error::Undefined`] or [`Error::TooLong`]: a
    ///   variable is not valid.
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
