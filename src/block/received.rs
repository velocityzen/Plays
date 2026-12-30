//! Playback settings that another Plays sets on a block when it casts here
//! (`crate::receiving`).
//!
//! These are the picture adjustments, the delays, the speed of the subtitles,
//! the tone mapping, the filters and the sound effects. The block sets them all
//! at once, without notes.

use gpui::Context;

use super::Block;
use crate::equalizer::BlockEqualizer;
use crate::settings::{Debanding, Deblocking};
use crate::time::Seconds;
use media::Effects;
use media::fitting::Speed;
use media::framing::Adjustments;
use media::loudness::Measured;
use media::picture::Tone;

/// How a block plays. [`Block::play_as`] sets all of it at once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayedAs {
    pub picture: Adjustments,
    /// How long after the picture the sound is heard, in seconds. A negative
    /// value is before the picture.
    ///
    /// `subtitle_delay` is the same for the subtitles, measured from their own
    /// times.
    pub audio_delay: f64,
    pub subtitle_delay: f64,
    pub subtitle_speed: Speed,
    pub tone: Tone,
    pub deinterlace: bool,
    pub deblocking: Deblocking,
    pub debanding: Debanding,
    pub effects: Effects,
    /// The loudness of an audio track, if the other Plays knows it.
    pub loudness: Option<Measured>,
}

impl Block {
    /// Marks the current source as one that another Plays casts here.
    ///
    /// Plays then does not add it to the recent files, even if the playlist
    /// plays it again. Its URL does not work after the cast ends.
    pub fn set_received(&mut self) {
        self.received = Some(self.playback.local().source().clone());
    }

    /// Sets how the block plays from now on. The delays are rounded to whole
    /// milliseconds.
    pub fn play_as(&mut self, played: PlayedAs, cx: &mut Context<Self>) {
        self.adjustments = played.picture;
        // To the millisecond, as the shortcuts set them.
        let milliseconds = |seconds: f64| Seconds((seconds * 1000.0).round() / 1000.0);
        self.playback
            .set_audio_delay(milliseconds(played.audio_delay));
        self.playback.set_subtitle_speed(played.subtitle_speed);
        self.playback
            .set_subtitle_delay(milliseconds(played.subtitle_delay));
        self.tone.set(played.tone);
        // As the other Plays has it, whatever Settings say here.
        self.equalizer = BlockEqualizer::fixed(played.effects.equalizer);
        self.set_effects(played.effects, cx);
        self.sent_loudness = played.loudness;
        self.refilter(
            filters::Filters {
                deinterlace: played.deinterlace,
                deblock: played.deblocking.filtered(),
                deband: played.debanding.filtered(),
            },
            cx,
        );
        self.picture_settings_changed(cx);
        cx.notify();
    }
}

#[cfg(test)]
#[path = "tests/received.rs"]
mod tests;
