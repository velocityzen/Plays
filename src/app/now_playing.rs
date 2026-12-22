//! What plays, for the AirPlay speakers that show it: the block that keys
//! go to in the player window in front, through the output it plays
//! through, if its sound plays here rather than where it casts. Looked at
//! as anything changes (`changes`), never from time to time: a speaker
//! counts the progress on by itself, and is told again only as the song,
//! its cover, where it is, or whether it plays changes.

use std::time::Instant;

use airplay::{Artwork, NowPlaying, Progress};
use gpui::App;

use crate::api;
use crate::audio::AudioEngine;
use crate::block::Block;

/// Tell the speakers what plays now.
pub(super) fn look(cx: &mut App) {
    let front = api::front_window(cx)
        .and_then(|window| window.read(cx).ok()?.active_player())
        .and_then(|block| {
            let block = block.read(cx);
            Some((block.sound_device().cloned(), now_playing(block)?))
        });
    match front {
        Some((device, now)) => AudioEngine::show(device.as_ref(), Some(now), cx),
        None => AudioEngine::show(None, None, cx),
    }
}

/// What `block` plays, as a speaker shows it: its tags' title, else its
/// label or its file's name; the artist, else the album artist; the album;
/// its cover; and how far through it is. None while it casts, opens or has
/// failed, or what it plays has no sound.
pub(super) fn now_playing(block: &Block) -> Option<NowPlaying> {
    let player = block.player();
    if block.casting().is_some() || !player.is_known() || player.error().is_some() {
        return None;
    }
    let info = player.info().filter(|info| info.has_audio)?;
    let named = || {
        let stem = block.header_stem().map(String::from);
        stem.unwrap_or_else(|| block.header_title().to_string())
    };
    let given = |text: &Option<String>| text.clone().filter(|text| !text.trim().is_empty());
    let playing = block.has_started();
    let progress = block
        .duration()
        .filter(|duration| duration.is_finite() && *duration > 0.0)
        .map(|duration| Progress {
            position: block.position(),
            at: Instant::now(),
            speed: if playing { player.speed() } else { 0.0 },
            duration,
        });
    Some(NowPlaying {
        title: given(&info.title).unwrap_or_else(named),
        artist: given(&info.artist).or_else(|| given(&info.album_artist)),
        album: given(&info.album),
        artwork: player.speaker_cover().and_then(Artwork::of),
        playing,
        progress,
    })
}

#[cfg(test)]
#[path = "tests/now_playing.rs"]
mod tests;
