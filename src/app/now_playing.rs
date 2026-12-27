//! What AirPlay speakers show about the media that plays.
//!
//! A speaker shows the focused block of the front player window, if the sound
//! of that block goes through this speaker. A block that is cast to a device
//! is not shown.
//!
//! The information is checked each time something in the app changes
//! (`changes`). A speaker counts the time by itself. It gets an update only
//! when the song, the cover, the position or the play state changes.
//!
//! A speaker can also send commands, from its buttons, its touch surface, Siri
//! or a remote control. The block that it shows carries them out (`asked`).

use std::time::Instant;

use airplay::{Artwork, Command, NowPlaying, Progress};
use gpui::App;
use serde_json::{Value, json};

use crate::api::{self, Invocation, Source};
use crate::audio::AudioEngine;
use crate::block::Block;
use crate::settings::AudioDevice;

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

/// The speaker of the output that plays through `device`, or the app's
/// with `None`, asks for `command`: the block it shows does it, as the
/// command it names, from the speaker. A speaker that shows no block, as
/// the block in front plays through another output, asks for nothing.
pub(super) fn asked(device: Option<AudioDevice>, command: Command, cx: &mut App) {
    let Some(window) = api::front_window(cx) else {
        return;
    };
    let Some((window_id, block)) = window
        .read(cx)
        .ok()
        .and_then(|front| Some((front.id(), front.active_player()?)))
    else {
        return;
    };
    let shown = block.read(cx);
    let own = shown.sound_device().map(|own| &own.id);
    if own != device.as_ref().map(|device| &device.id) || now_playing(shown).is_none() {
        log::debug!("speaker: asked for {command:?}, which shows no block");
        return;
    }
    let position = shown.position();
    let Some((name, args)) = run_for(command, position) else {
        return;
    };
    let invocation = Invocation::new(name)
        .with_args(args)
        .in_window(window_id.to_string())
        .on_block(shown.id().to_string())
        .from(Source::Speaker);
    if let Err(err) = api::run(invocation, cx) {
        log::info!("speaker: {name}: {err}");
    }
}

/// The command that does what a speaker asks for, with its arguments, for
/// a block `position` seconds in; none for the end of fast-forward or
/// rewind, as each step of them seeks once.
fn run_for(command: Command, position: f64) -> Option<(&'static str, Value)> {
    let seek = |time: f64| Some(("block.playback.seek", json!({ "time": time.max(0.0) })));
    let plain = |name| Some((name, Value::Null));
    match command {
        Command::PlayPause => plain("block.playback.play_pause"),
        Command::Play => plain("block.playback.play"),
        Command::Pause | Command::Stop => plain("block.playback.pause"),
        Command::Next => plain("block.playback.next_file"),
        Command::Previous => plain("block.playback.previous_file"),
        Command::FastForward => plain("block.playback.seek_forward"),
        Command::Rewind => plain("block.playback.seek_backward"),
        Command::Resume => None,
        Command::VolumeUp => plain("block.audio.volume_up"),
        Command::VolumeDown => plain("block.audio.volume_down"),
        Command::MuteToggle => plain("block.audio.mute.toggle"),
        Command::Seek(to) => seek(to.as_secs_f64()),
        Command::SkipForward(by) => seek(position + by.as_secs_f64()),
        Command::SkipBack(by) => seek(position - by.as_secs_f64()),
    }
}

/// What `block` plays, as a speaker shows it. None while it casts, opens or
/// has failed, or what it plays has no sound.
pub(super) fn now_playing(block: &Block) -> Option<NowPlaying> {
    let has_sound = block.player().info().is_some_and(|info| info.has_audio);
    if block.casting().is_some() || !has_sound {
        return None;
    }
    described(block)
}

/// What `block` plays, here or on the device it casts to: its tags' title,
/// else its label or its file's name; the artist, else the album artist;
/// the album; its cover; and how far through it is. None while it opens or
/// has failed, but where a device plays it all the same.
pub(super) fn described(block: &Block) -> Option<NowPlaying> {
    let player = block.player();
    if block.casting().is_none() && (!player.is_known() || player.error().is_some()) {
        return None;
    }
    let named = || {
        let stem = block.header_stem().map(String::from);
        stem.unwrap_or_else(|| block.header_title().to_string())
    };
    let tags = player.info().map(|info| block.tags(&info));
    let tags = tags.unwrap_or_default();
    let playing = block.has_started();
    let progress = block
        .duration()
        .filter(|duration| duration.is_finite() && *duration > 0.0)
        .map(|duration| Progress {
            position: block.position(),
            at: Instant::now(),
            speed: if playing { block.speed() } else { 0.0 },
            duration,
        });
    Some(NowPlaying {
        artist: tags.artist_or_album_artist().map(str::to_owned),
        title: tags.title.unwrap_or_else(named),
        album: tags.album,
        artwork: player.speaker_cover().and_then(Artwork::of),
        playing,
        progress,
    })
}

#[cfg(test)]
#[path = "tests/now_playing.rs"]
mod tests;
