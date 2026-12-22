//! A block played as another Plays that casts to this one asks
//! (`crate::receiving`): its picture's adjustments, its delays, the speed
//! of its subtitles, its tone mapping and its filters, set all at once,
//! as resuming a file sets them, with no notes.

use gpui::Context;

use super::Block;
use crate::settings::Deblocking;
use crate::time::Seconds;
use media::fitting::Speed;
use media::framing::Adjustments;
use media::picture::Tone;

/// How a block plays, set as a whole (`Block::play_as`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayedAs {
    pub picture: Adjustments,
    /// Seconds the sound is heard after the picture, and subtitles show
    /// after their times (negative: before).
    pub audio_delay: f64,
    pub subtitle_delay: f64,
    pub subtitle_speed: Speed,
    pub tone: Tone,
    pub deinterlace: bool,
    pub deblocking: Deblocking,
}

impl Block {
    /// Another Plays casts here what it plays: that stays out of the files
    /// and streams played lately, played again from its playlist too, as
    /// its URL opens nothing once the cast ends.
    pub fn set_received(&mut self) {
        self.received = Some(self.playback.local().source().clone());
    }

    /// Play as `played` says, from now on.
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
        self.refilter(
            filters::Filters {
                deinterlace: played.deinterlace,
                deblock: played.deblocking.filtered(),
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
