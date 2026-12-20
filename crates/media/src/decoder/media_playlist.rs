//! An HLS media playlist as Plays serves it to FFmpeg: cut to start at one
//! of its segments, and to end.

use hls::{Key, Map, MediaPlaylist};

/// `playlist` as FFmpeg reads it, from segment `first` on, as a list that
/// ends: each segment keeps its sequence number, its key and its map. Of a
/// live stream, FFmpeg reads the segments listed now.
pub(super) fn cut(playlist: &MediaPlaylist, first: usize) -> String {
    let mut text = String::from("#EXTM3U\n");
    let mut line = |line: &str| {
        text.push_str(line);
        text.push('\n');
    };
    for tag in &playlist.tags {
        line(tag);
    }
    line(&format!(
        "#EXT-X-MEDIA-SEQUENCE:{}",
        playlist.sequence_of(first)
    ));
    let before = (playlist.segments.get(first)).map_or(0, |segment| segment.discontinuities);
    let discontinuity = playlist.discontinuity_sequence.saturating_add(before);
    if discontinuity > 0 {
        line(&format!("#EXT-X-DISCONTINUITY-SEQUENCE:{discontinuity}"));
    }
    let (mut key, mut map) = (None, None);
    for (at, segment) in playlist.segments.iter().enumerate().skip(first) {
        let segment_key = segment.key.as_ref().map(Key::tag);
        if segment_key != key {
            // A clear first segment needs no key of none.
            if segment_key.is_some() || at > first {
                line(segment_key.as_deref().unwrap_or("#EXT-X-KEY:METHOD=NONE"));
            }
            key = segment_key;
        }
        let segment_map = segment.map.as_ref().map(Map::tag);
        if segment_map != map {
            if let Some(tag) = &segment_map {
                line(tag);
            }
            map = segment_map;
        }
        for tag in &segment.tags {
            // Counted in the discontinuity sequence above.
            if at == first && tag == "#EXT-X-DISCONTINUITY" {
                continue;
            }
            line(tag);
        }
        if let Some((offset, length)) = segment.range {
            line(&format!("#EXT-X-BYTERANGE:{length}@{offset}"));
        }
        line(segment.url.as_str());
    }
    line("#EXT-X-ENDLIST");
    text
}

#[cfg(test)]
#[path = "tests/media_playlist.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/media_playlist_properties.rs"]
mod properties;
