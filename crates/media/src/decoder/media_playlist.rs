//! Writes the HLS media playlist that Plays gives to FFmpeg.
//!
//! It starts at a chosen segment and always has an end, also for a live
//! stream.

use hls::MediaPlaylist;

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
    // Compared as they're listed, not as written: segments share them, and
    // a tag can be long.
    let (mut key, mut map) = (None, None);
    for (at, segment) in playlist.segments.iter().enumerate().skip(first) {
        if segment.key.as_ref() != key {
            key = segment.key.as_ref();
            match key {
                Some(key) => line(&key.tag()),
                // A clear first segment needs no key of none.
                None => line("#EXT-X-KEY:METHOD=NONE"),
            }
        }
        if segment.map.as_ref() != map {
            map = segment.map.as_ref();
            if let Some(map) = map {
                line(&map.tag());
            }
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
