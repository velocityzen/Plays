//! An HLS master playlist cut down to the variant that plays, and the
//! variants it may switch to as it plays.
//!
//! Handed a master playlist, FFmpeg opens every variant it lists, one after
//! another, a segment or three of each, before the first frame; and as it
//! plays it reads each one whose streams aren't discarded. One offering a
//! dozen sizes of the same picture takes most of a minute to open, and then
//! wants the bandwidth of all of them. So, as a browser does, the variant is
//! picked first: the best within the resolution limit. FFmpeg opens a
//! playlist listing it alone, with the sound and subtitles it plays with.
//! The player then switches between the variants with a picture that play
//! as that one does (`versions`): each is a playlist listing it alone.

use anyhow::{Context as _, Result};
use url::Url;

use super::fetch::fetch;
use crate::source::Source;

/// A master playlist longer than this isn't cut down.
const MAX_PLAYLIST_BYTES: usize = 1 << 20;

/// How a playlist's CODECS names each sound codec, before the first dot.
const SOUND_CODECS: [&str; 9] = [
    "mp4a", "ac-3", "ec-3", "ac-4", "opus", "flac", "alac", "mha1", "mhm1",
];

/// The text of `source`, and where it came from after redirects, when it
/// names an HLS playlist over HTTP that is not too long.
pub(super) fn master(source: &Source, stop: impl Fn() -> bool) -> Result<Option<(String, Url)>> {
    let Source::Url(location) = source else {
        return Ok(None);
    };
    let Some(url) = Url::parse(location).ok().filter(is_playlist) else {
        return Ok(None);
    };
    let fetched = fetch(
        location,
        ffmpeg_safe::network_options(),
        MAX_PLAYLIST_BYTES,
        stop,
    )
    .with_context(|| format!("could not open {source}"))?;
    let Some(fetched) = fetched else {
        return Ok(None);
    };
    // Its addresses are relative to where it came from, after redirects.
    let base = Url::parse(&fetched.location).unwrap_or(url);
    Ok(String::from_utf8(fetched.body)
        .ok()
        .map(|text| (text, base)))
}

/// Whether `url` names an HLS playlist, over HTTP.
fn is_playlist(url: &Url) -> bool {
    let path = url.path().to_ascii_lowercase();
    matches!(url.scheme(), "http" | "https") && (path.ends_with(".m3u8") || path.ends_with(".m3u"))
}

/// `playlist` as a `data:` URL. FFmpeg takes a playlist for HLS only when
/// its name or type says so, and a `data:` URL has neither: a comment, last,
/// names it.
pub(super) fn data_url(playlist: &str) -> String {
    format!("data:application/vnd.apple.mpegurl,{playlist}# .m3u8")
}

/// The master playlist `text`, which came from `base`, cut down to the
/// variant to play and the renditions it plays with, every address in it
/// made whole. `None` unless it lists more than one variant, or when it
/// can't be cut as it is: it defines variables, a variant names no playlist,
/// or one kept is anywhere but HTTP.
pub(super) fn one_variant(text: &str, base: &Url, max_short_side: Option<u32>) -> Option<String> {
    let lines = master_lines(text)?;
    let variants = variants(&lines)?;
    if variants.len() < 2 {
        return None;
    }
    let chosen = choose(&variants, max_short_side)?;
    cut(&lines, &variants, chosen, base)
}

/// The lines of the master playlist `text`; `None` if it is not one that
/// can be cut as it is, as it defines variables.
fn master_lines(text: &str) -> Option<Vec<&str>> {
    let lines: Vec<&str> = text.lines().collect();
    let first = lines.first()?.trim_start_matches('\u{feff}').trim_end();
    if first != "#EXTM3U" || lines.iter().any(|l| l.starts_with("#EXT-X-DEFINE")) {
        return None;
    }
    Some(lines)
}

/// The variants of a stream a master playlist lists, to switch between as
/// it plays.
#[derive(Debug, PartialEq)]
pub(super) struct Ladder {
    /// Lightest first.
    pub versions: Vec<Version>,
    /// The one to start at: the best within the resolution limit.
    pub start: usize,
    /// The playlists of the renditions every version plays with, made whole.
    pub renditions: Vec<String>,
}

/// A variant the player may switch to.
#[derive(Debug, PartialEq)]
pub(super) struct Version {
    /// Its bitrate, as the master playlist says, in bits a second.
    pub bandwidth: u64,
    /// The shorter side of its picture, when the master playlist says.
    pub short_side: Option<u32>,
    /// Its playlist's address, made whole.
    pub playlist: String,
    /// What FFmpeg opens to play it: a `data:` URL of a master playlist
    /// listing it alone, with its renditions.
    pub master: String,
}

/// The variants the master playlist `text`, which came from `base`, lists
/// that play as the one to play within `max_short_side` plays: with a
/// picture within the limit, or no bigger than the one to play where none
/// is, a bitrate, the same codecs and the same renditions. `None` unless
/// it lists more than one, or when it can't be cut as it is.
pub(super) fn versions(text: &str, base: &Url, max_short_side: Option<u32>) -> Option<Ladder> {
    let lines = master_lines(text)?;
    let variants = variants(&lines)?;
    let chosen = choose(&variants, max_short_side).filter(|v| !v.sound_only)?;
    let limit = max_short_side.map(|max| chosen.short_side.map_or(max, |side| side.max(max)));
    let fits = |v: &Variant| match (v.short_side, limit) {
        (Some(side), Some(limit)) => side <= limit,
        _ => true,
    };
    let mut alike: Vec<&Variant> = variants
        .iter()
        .filter(|v| !v.sound_only && v.bandwidth > 0 && fits(v) && v.plays_as(chosen))
        .collect();
    if alike.len() < 2 || chosen.bandwidth == 0 {
        return None;
    }
    alike.sort_by_key(|v| v.bandwidth);
    let mut versions = Vec::new();
    for variant in &alike {
        versions.push(Version {
            bandwidth: variant.bandwidth,
            short_side: variant.short_side,
            playlist: whole(base, variant.uri)?,
            master: data_url(&cut(&lines, &variants, variant, base)?),
        });
    }
    let renditions = lines
        .iter()
        .filter_map(|line| line.strip_prefix("#EXT-X-MEDIA:"))
        .filter(|list| chosen.plays_with(list))
        .filter_map(|list| attribute(&attributes(list), "URI").map(|uri| whole(base, uri)))
        .collect::<Option<Vec<String>>>()?;
    Some(Ladder {
        start: alike.iter().position(|v| v.at == chosen.at)?,
        versions,
        renditions,
    })
}

/// The master playlist of `lines`, which lists `variants`, cut down to
/// `chosen` and the renditions it plays with, every address in it made
/// whole; `None` if one kept is anywhere but HTTP.
fn cut(lines: &[&str], variants: &[Variant], chosen: &Variant, base: &Url) -> Option<String> {
    let mut cut = String::new();
    for (at, line) in lines.iter().enumerate() {
        let kept = if at == chosen.at {
            line.to_string()
        } else if at == chosen.uri_at {
            whole(base, chosen.uri)?
        } else if variants.iter().any(|v| v.at == at || v.uri_at == at)
            || line.starts_with("#EXT-X-I-FRAME-STREAM-INF:")
        {
            continue;
        } else if let Some(list) = line.strip_prefix("#EXT-X-MEDIA:") {
            if !chosen.plays_with(list) {
                continue;
            }
            rendition(list, base)?
        } else {
            line.to_string()
        };
        cut.push_str(&kept);
        cut.push('\n');
    }
    Some(cut)
}

/// A variant a master playlist lists.
#[derive(Debug)]
struct Variant<'a> {
    /// The line of its `#EXT-X-STREAM-INF` tag.
    at: usize,
    /// The line naming its playlist, and what it says.
    uri_at: usize,
    uri: &'a str,
    attributes: Vec<(&'a str, &'a str)>,
    bandwidth: u64,
    /// The shorter side of its picture, when it says.
    short_side: Option<u32>,
    /// It has sound and no picture.
    sound_only: bool,
}

impl Variant<'_> {
    /// Whether it plays as `other` does, so that one may follow the other:
    /// with codecs of the same kinds, as far as the playlist says, and the
    /// same groups of renditions.
    fn plays_as(&self, other: &Variant) -> bool {
        let kinds = |v: &Variant| {
            attribute(&v.attributes, "CODECS").map(|codecs| {
                let mut kinds: Vec<String> = codecs
                    .split(',')
                    .map(|codec| codec.trim().split('.').next().unwrap_or_default())
                    .map(str::to_ascii_lowercase)
                    .collect();
                kinds.sort();
                kinds
            })
        };
        kinds(self) == kinds(other)
            && ["AUDIO", "VIDEO", "SUBTITLES", "CLOSED-CAPTIONS"]
                .iter()
                .all(|group| {
                    attribute(&self.attributes, group) == attribute(&other.attributes, group)
                })
    }

    /// Whether the rendition whose `#EXT-X-MEDIA` attributes are `list` is in
    /// one of the groups this plays with. A variant names each group by the
    /// type of rendition in it: AUDIO, VIDEO, SUBTITLES, CLOSED-CAPTIONS.
    fn plays_with(&self, list: &str) -> bool {
        let rendition = attributes(list);
        let (Some(kind), Some(group)) = (
            attribute(&rendition, "TYPE"),
            attribute(&rendition, "GROUP-ID"),
        ) else {
            return false;
        };
        attribute(&self.attributes, kind) == Some(group)
    }
}

/// The variants in a master playlist's `lines`, each with the line naming
/// its playlist; `None` if one has none.
fn variants<'a>(lines: &[&'a str]) -> Option<Vec<Variant<'a>>> {
    let mut variants = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let Some(list) = line.strip_prefix("#EXT-X-STREAM-INF:") else {
            continue;
        };
        let (uri_at, uri) = lines
            .iter()
            .enumerate()
            .skip(at + 1)
            .map(|(at, line)| (at, line.trim()))
            .find(|(_, line)| !line.is_empty() && !line.starts_with('#'))?;
        let attributes = attributes(list);
        let short_side = attribute(&attributes, "RESOLUTION")
            .and_then(|size| size.split_once('x'))
            .and_then(|(width, height)| Some(width.parse::<u32>().ok()?.min(height.parse().ok()?)));
        let sound_only = short_side.is_none()
            && attribute(&attributes, "CODECS")
                .is_some_and(|codecs| codecs.split(',').all(is_sound));
        variants.push(Variant {
            at,
            uri_at,
            uri,
            bandwidth: attribute(&attributes, "BANDWIDTH")
                .and_then(|b| b.parse().ok())
                .unwrap_or(0),
            attributes,
            short_side,
            sound_only,
        });
    }
    Some(variants)
}

/// Whether `codec`, as a playlist's CODECS names it, is a sound codec.
fn is_sound(codec: &str) -> bool {
    let kind = codec.trim().split('.').next().unwrap_or_default();
    SOUND_CODECS
        .iter()
        .any(|sound| kind.eq_ignore_ascii_case(sound))
}

/// The variant to play: of those with a picture, if any, the one with the
/// most bandwidth whose picture fits within `max_short_side`, or of the
/// smallest if none does; the first listed of equals.
fn choose<'v, 'a>(
    variants: &'v [Variant<'a>],
    max_short_side: Option<u32>,
) -> Option<&'v Variant<'a>> {
    let pictures: Vec<&Variant> = variants.iter().filter(|v| !v.sound_only).collect();
    let pool = if pictures.is_empty() {
        variants.iter().collect()
    } else {
        pictures
    };
    let fits = |v: &&Variant| match (v.short_side, max_short_side) {
        (Some(side), Some(max)) => side <= max,
        _ => true,
    };
    let mut candidates: Vec<&Variant> = pool.iter().copied().filter(fits).collect();
    if candidates.is_empty() {
        let smallest = pool.iter().filter_map(|v| v.short_side).min();
        candidates = pool
            .into_iter()
            .filter(|v| v.short_side == smallest)
            .collect();
    }
    candidates.into_iter().reduce(|best, v| {
        if v.bandwidth > best.bandwidth {
            v
        } else {
            best
        }
    })
}

/// The `#EXT-X-MEDIA` tag with attributes `list`, its playlist's address
/// made whole; `None` if that's anywhere but HTTP.
fn rendition(list: &str, base: &Url) -> Option<String> {
    let mut written = Vec::new();
    for (name, value) in attributes(list) {
        if name == "URI" {
            written.push(format!("URI=\"{}\"", whole(base, unquoted(value))?));
        } else {
            written.push(format!("{name}={value}"));
        }
    }
    Some(format!("#EXT-X-MEDIA:{}", written.join(",")))
}

/// `uri`, relative to `base`, made whole; `None` if it's anywhere but HTTP.
fn whole(base: &Url, uri: &str) -> Option<String> {
    base.join(uri)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https"))
        .map(String::from)
}

/// A tag's attributes, from its `list`: each `NAME=value` as written, a
/// quoted value with its quotes, which may hold commas.
fn attributes(list: &str) -> Vec<(&str, &str)> {
    let mut found = Vec::new();
    let mut rest = list;
    while let Some((name, after)) = rest.split_once('=') {
        let end = match after.strip_prefix('"') {
            Some(quoted) => quoted.find('"').map_or(after.len(), |close| close + 2),
            None => after.find(',').unwrap_or(after.len()),
        };
        found.push((name.trim(), &after[..end]));
        rest = after[end..].strip_prefix(',').unwrap_or(&after[end..]);
    }
    found
}

/// The value of attribute `name`, its quotes taken off.
fn attribute<'a>(attributes: &[(&str, &'a str)], name: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, value)| unquoted(value))
}

/// `value` without the quotes around it, if it has them.
fn unquoted(value: &str) -> &str {
    value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(value)
}

#[cfg(test)]
#[path = "tests/hls.rs"]
mod tests;
