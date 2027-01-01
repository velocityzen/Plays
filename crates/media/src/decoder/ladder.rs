//! Reads the playlist of an HLS stream before FFmpeg opens the stream.
//!
//! A master playlist lists several variants of the same content, for example
//! in different sizes. FFmpeg opens all of them before it shows the first
//! frame, and then reads all of them during playback. This can take most of a
//! minute and needs a lot of bandwidth.
//!
//! Plays therefore chooses a variant first, which is the best one within the
//! size limit. It gives FFmpeg a new master playlist with only this variant
//! and its audio and subtitles. Plays also delivers the playlists and segments
//! to FFmpeg (`versions`), so it can switch to a similar variant during
//! playback. If a variant does not open, the next best one is tried.
//!
//! A stream that has only a media playlist is handled as a stream with one
//! variant. A playlist on disk is read in the same way, but it can refer only
//! to files. A playlist from the network can refer only to HTTP addresses
//! (`Reach`).

use std::io::Read as _;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use ffmpeg_safe::Connection;
use url::Url;

use super::segments::{Ffmpeg, Files, Network};
use crate::certificates::Certificates;
use crate::source::Source;

/// A playlist longer than this isn't read.
const MAX_PLAYLIST_BYTES: usize = 1 << 20;

/// The content types a server names an HLS playlist by, as FFmpeg takes
/// them.
const PLAYLIST_TYPES: [&str; 4] = [
    "application/vnd.apple.mpegurl",
    "audio/mpegurl",
    "application/x-mpegurl",
    "audio/x-mpegurl",
];

/// What an HLS stream's playlists reach, and so what Plays reads of it:
/// one over the network only HTTP, one on disk only files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Reach {
    #[default]
    Network,
    Files,
}

impl Reach {
    /// Returns `true` if a playlist of this kind can refer to `url`.
    pub fn reaches(self, url: &Url) -> bool {
        match self {
            Self::Network => matches!(url.scheme(), "http" | "https"),
            Self::Files => url.scheme() == "file",
        }
    }

    /// Returns the reader for the playlists, segments and keys of the stream,
    /// whose servers prove their identity with `certificates`.
    pub fn network(self, certificates: &Certificates) -> Arc<dyn Network> {
        match self {
            Self::Network => Arc::new(Ffmpeg(certificates.clone())),
            Self::Files => Arc::new(Files),
        }
    }

    /// Returns the options for FFmpeg, which limit it to the same kind of
    /// addresses.
    pub fn options(self) -> ffmpeg_next::Dictionary<'static> {
        match self {
            Self::Network => ffmpeg_safe::network_options(),
            Self::Files => {
                let mut options = ffmpeg_next::Dictionary::new();
                options.set("protocol_whitelist", ffmpeg_safe::FILE_PROTOCOLS);
                options
            }
        }
    }
}

/// The master playlist of `source`, if it is an HLS stream, and what it
/// reaches: as its server or file lists it, or one listing it alone where
/// it is a media playlist. Its server proves itself with one of the
/// `certificates` where it's there. Network reads give up once `stop` says so.
pub(super) fn read(
    source: &Source,
    certificates: &Certificates,
    stop: impl Fn() -> bool,
) -> Result<Option<(hls::Master, Reach)>> {
    let master = match source {
        Source::File(path) => read_file(source, path)?.map(|master| (master, Reach::Files)),
        Source::Url(location) => {
            let certificate = certificates.of(location);
            read_url(source, location, certificate, stop)?.map(|master| (master, Reach::Network))
        }
    };
    Ok(master)
}

/// The master playlist of the file at `path`, if it is HLS as FFmpeg finds
/// it: its name says it is a playlist (`.m3u8`, `.m3u`), and it starts as
/// one and names variants, a target duration or a media sequence.
fn read_file(source: &Source, path: &Path) -> Result<Option<hls::Master>> {
    let named = (path.extension().and_then(|extension| extension.to_str()))
        .is_some_and(|extension| matches!(extension.to_ascii_lowercase().as_str(), "m3u8" | "m3u"));
    if !named {
        return Ok(None);
    }
    let mut body = Vec::new();
    let limited = u64::try_from(MAX_PLAYLIST_BYTES).unwrap_or(u64::MAX) + 1;
    (std::fs::File::open(path).and_then(|file| file.take(limited).read_to_end(&mut body)))
        .with_context(|| format!("could not read {source}"))?;
    let Ok(text) = String::from_utf8(body) else {
        return Ok(None);
    };
    if !is_hls(&text) {
        return Ok(None);
    }
    anyhow::ensure!(
        text.len() <= MAX_PLAYLIST_BYTES,
        "{source} is too long for a playlist"
    );
    let base = (std::path::absolute(path).ok())
        .and_then(|path| Url::from_file_path(path).ok())
        .with_context(|| format!("{source} has no address"))?;
    parsed(source, &text, base).map(Some)
}

/// Whether `text` starts as an HLS playlist and names variants, a target
/// duration or a media sequence, as FFmpeg finds HLS.
fn is_hls(text: &str) -> bool {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    text.starts_with("#EXTM3U")
        && [
            "#EXT-X-STREAM-INF:",
            "#EXT-X-TARGETDURATION:",
            "#EXT-X-MEDIA-SEQUENCE:",
        ]
        .iter()
        .any(|tag| text.contains(tag))
}

/// The master playlist at `location`, if it is HLS over HTTP. It is if
/// its address names a playlist (`.m3u8`, `.m3u`), or else if its server
/// says so by its content type: asked, unless its address names a media
/// file Plays opens.
fn read_url(
    source: &Source,
    location: &str,
    certificate: Option<&str>,
    stop: impl Fn() -> bool,
) -> Result<Option<hls::Master>> {
    let Some(url) = Url::parse(location)
        .ok()
        .filter(|url| Reach::Network.reaches(url))
    else {
        return Ok(None);
    };
    if names_media(&url) {
        return Ok(None);
    }
    let options = ffmpeg_safe::network_options();
    let mut connection = Connection::open(location.as_bytes(), certificate, options, &stop)
        .with_context(|| format!("could not open {source}"))?;
    let typed = connection
        .mime_type()
        .is_some_and(|kind| is_playlist_type(&kind));
    if !names_playlist(&url) && !typed {
        return Ok(None);
    }
    let body = (connection.read_all(MAX_PLAYLIST_BYTES, &stop))
        .with_context(|| format!("could not read {source}"))?
        .with_context(|| format!("{source} is too long for a playlist"))?;
    // Its addresses are relative to where it came from, after redirects.
    let base = (connection.location())
        .and_then(|location| Url::parse(&location).ok())
        .unwrap_or(url);
    let text = String::from_utf8(body).with_context(|| format!("{source} is not text"))?;
    parsed(source, &text, base).map(Some)
}

/// The master playlist `text` of `source`, which came from `base`, or one
/// listing it alone where it is a media playlist.
fn parsed(source: &Source, text: &str, base: Url) -> Result<hls::Master> {
    let master = if hls::is_master(text) {
        hls::Master::parse(text, &base)
    } else {
        hls::MediaPlaylist::parse(text, &base, None).map(|_| alone(base))
    };
    master.with_context(|| format!("{source} is not an HLS playlist Plays reads"))
}

/// A master playlist listing the media playlist at `url` alone.
fn alone(url: Url) -> hls::Master {
    hls::Master {
        variants: vec![hls::Variant {
            url,
            attributes: hls::Attributes::default(),
            listed: 0,
        }],
        renditions: Vec::new(),
        tags: Vec::new(),
        variables: hls::Variables::default(),
        start: None,
    }
}

/// Whether `url`'s path names an HLS playlist.
fn names_playlist(url: &Url) -> bool {
    let path = url.path().to_ascii_lowercase();
    path.ends_with(".m3u8") || path.ends_with(".m3u")
}

/// Whether `url`'s path names a file of a format Plays opens.
fn names_media(url: &Url) -> bool {
    let name = url.path().rsplit('/').next().unwrap_or_default();
    (name.rsplit_once('.')).is_some_and(|(_, extension)| file_types::format_of(extension).is_some())
}

/// Whether the content type `kind`, as a server names it, is an HLS
/// playlist's.
fn is_playlist_type(kind: &str) -> bool {
    let kind = kind.split(';').next().unwrap_or_default().trim();
    PLAYLIST_TYPES
        .iter()
        .any(|playlist| kind.eq_ignore_ascii_case(playlist))
}

/// `playlist` as a `data:` URL. FFmpeg takes a playlist for HLS only when
/// its name or type says so, and a `data:` URL has neither: a comment, last,
/// names it.
pub(super) fn data_url(playlist: &str) -> String {
    format!("data:application/vnd.apple.mpegurl,{playlist}# .m3u8")
}

/// The variants of a stream to open it in, from one to start at, to switch
/// between as it plays.
#[derive(Debug, PartialEq)]
pub(super) struct Ladder {
    /// Lightest first.
    pub versions: Vec<Version>,
    /// The one to start at.
    pub start: usize,
    /// The playlists of the renditions every version plays with, made whole.
    pub renditions: Vec<String>,
    /// What its master playlist defines, for its media playlists to import.
    pub variables: hls::Variables,
    /// Where its master playlist asks to start, if it does.
    pub asks: Option<hls::Start>,
    /// What its playlists reach.
    pub reach: Reach,
}

/// A variant the player may switch to.
#[derive(Debug, PartialEq)]
pub(super) struct Version {
    /// Its bitrate, as the master playlist says, in bits a second: 0 where
    /// it says none.
    pub bandwidth: u64,
    /// The shorter side of its picture, when the master playlist says.
    pub short_side: Option<u32>,
    /// Its playlist's address, made whole.
    pub playlist: String,
    /// What FFmpeg opens to play it: a `data:` URL of a master playlist
    /// listing it alone, with its renditions.
    pub master: String,
}

/// The ladders to open `master` in, in turn, till one opens: of the
/// variants it picks from to play within `max_short_side`, the one with the
/// most bandwidth first, the lightest last. Each starts at its variant,
/// with, if it `switches`, the others with a picture to switch to as it
/// plays: those that play as it does, with a bitrate, within the limit, or
/// no bigger than the first where none is. A variant, or a rendition it
/// plays with, beyond what the stream reaches (`reach`) isn't opened.
pub(super) fn ladders(
    master: &hls::Master,
    reach: Reach,
    max_short_side: Option<u32>,
    switches: bool,
) -> Vec<Ladder> {
    let candidates = candidates(&master.variants, max_short_side);
    let Some(first) = candidates.first() else {
        return Vec::new();
    };
    let limit = max_short_side.map(|max| first.short_side().map_or(max, |side| side.max(max)));
    let fits = |variant: &hls::Variant| match (variant.short_side(), limit) {
        (Some(side), Some(limit)) => side <= limit,
        _ => true,
    };
    let switchable = |variant: &hls::Variant| !variant.is_sound_only() && bandwidth(variant) > 0;
    let ladder = |variant: &hls::Variant| {
        let mut alike: Vec<&hls::Variant> = (master.variants.iter())
            .filter(|other| switches && switchable(variant) && switchable(other))
            .filter(|other| reach.reaches(&other.url) && fits(other) && other.plays_as(variant))
            .collect();
        if alike.len() < 2 {
            alike = vec![variant];
        }
        alike.sort_by_key(|other| bandwidth(other));
        Some(Ladder {
            start: alike
                .iter()
                .position(|other| std::ptr::eq(*other, variant))?,
            versions: (alike.iter())
                .map(|other| version(master, other, reach))
                .collect::<Option<_>>()?,
            renditions: (master.renditions.iter())
                .filter(|rendition| variant.plays_with(rendition))
                .filter_map(|rendition| rendition.url.as_ref())
                .map(|url| reach.reaches(url).then(|| url.to_string()))
                .collect::<Option<_>>()?,
            variables: master.variables.clone(),
            asks: master.start,
            reach,
        })
    };
    candidates.into_iter().filter_map(ladder).collect()
}

/// The variants to play within `max_short_side`, the one with the most
/// bandwidth first, the first listed of equals: of those with a picture, if
/// any, those whose picture fits within it, or else those of the smallest.
fn candidates(variants: &[hls::Variant], max_short_side: Option<u32>) -> Vec<&hls::Variant> {
    let pictures: Vec<&hls::Variant> = variants.iter().filter(|v| !v.is_sound_only()).collect();
    let pool = if pictures.is_empty() {
        variants.iter().collect()
    } else {
        pictures
    };
    let fits = |variant: &&hls::Variant| match (variant.short_side(), max_short_side) {
        (Some(side), Some(max)) => side <= max,
        _ => true,
    };
    let mut candidates: Vec<&hls::Variant> = pool.iter().copied().filter(fits).collect();
    if candidates.is_empty() {
        let smallest = pool.iter().filter_map(|v| v.short_side()).min();
        candidates = pool
            .into_iter()
            .filter(|v| v.short_side() == smallest)
            .collect();
    }
    candidates.sort_by_key(|variant| std::cmp::Reverse(bandwidth(variant)));
    candidates
}

/// The bitrate `variant` says it has: 0 where it says none.
fn bandwidth(variant: &hls::Variant) -> u64 {
    variant.bandwidth().unwrap_or(0)
}

/// `variant` of `master` as a version to play; `None` if its playlist is
/// beyond `reach`.
fn version(master: &hls::Master, variant: &hls::Variant, reach: Reach) -> Option<Version> {
    reach.reaches(&variant.url).then(|| Version {
        bandwidth: bandwidth(variant),
        short_side: variant.short_side(),
        playlist: variant.url.to_string(),
        master: data_url(&listing(master, variant)),
    })
}

/// The master playlist listing `variant` of `master` alone, with the
/// renditions it plays with and the master's other tags, every address in
/// it made whole.
fn listing(master: &hls::Master, variant: &hls::Variant) -> String {
    let mut text = String::from("#EXTM3U\n");
    for tag in &master.tags {
        text += tag;
        text.push('\n');
    }
    let mut listed = vec![(
        variant.listed,
        format!("#EXT-X-STREAM-INF:{}\n{}", variant.attributes, variant.url),
    )];
    for rendition in (master.renditions.iter()).filter(|rendition| variant.plays_with(rendition)) {
        let mut attributes = rendition.attributes.clone();
        if let Some(url) = &rendition.url {
            attributes.set_quoted("URI", url.as_str());
        }
        listed.push((rendition.listed, format!("#EXT-X-MEDIA:{attributes}")));
    }
    // In the master's order, as FFmpeg numbers the streams by it.
    listed.sort_by_key(|(at, _)| *at);
    for (_, line) in listed {
        text += &line;
        text.push('\n');
    }
    text
}

#[cfg(test)]
#[path = "tests/ladder.rs"]
mod tests;
