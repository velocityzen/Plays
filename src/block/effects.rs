//! The sound effects of a block, which each file keeps.

use gpui::{App, Context};

use super::Block;
use media::{Effects, Source};

impl Block {
    /// Returns the sound effects that are on.
    pub fn effects(&self) -> Effects {
        self.playback.local().effects()
    }

    /// Turns night mode on or off, and shows a note.
    ///
    /// `turn` gets the current state and returns the new one. If the block has
    /// no sound, a note says so and nothing changes.
    pub fn turn_night_mode(&mut self, turn: impl FnOnce(bool) -> bool, cx: &mut Context<Self>) {
        if !self.playback.local().has_audio() {
            self.note("No audio", cx);
            return;
        }
        let effects = self.effects();
        let on = turn(effects.night_mode);
        self.set_effects(
            Effects {
                night_mode: on,
                ..effects
            },
            cx,
        );
        self.note_change(
            if on {
                "Night mode on"
            } else {
                "Night mode off"
            },
            cx,
        );
    }

    /// Returns `true` if the sound that plays has a center channel, which the
    /// dialogue boost makes louder.
    pub fn has_center_channel(&self) -> bool {
        let info = self.playback.local().info();
        info.and_then(|info| Some(info.audio_details.as_ref()?.center))
            .unwrap_or(false)
    }

    /// Turns the dialogue boost on or off, and shows a note.
    ///
    /// `turn` gets the current state and returns the new one. If the sound has
    /// no center channel to boost, a note says so and the boost does not turn
    /// on.
    pub fn turn_dialogue_boost(&mut self, turn: impl FnOnce(bool) -> bool, cx: &mut Context<Self>) {
        let effects = self.effects();
        let on = turn(effects.dialogue_boost);
        // One on since the file before still turns off.
        if on && !self.has_center_channel() {
            let has_audio = self.playback.local().has_audio();
            self.note(
                if has_audio {
                    "No center channel"
                } else {
                    "No audio"
                },
                cx,
            );
            return;
        }
        self.set_effects(
            Effects {
                dialogue_boost: on,
                ..effects
            },
            cx,
        );
        self.note_change(
            if on {
                "Dialogue boost on"
            } else {
                "Dialogue boost off"
            },
            cx,
        );
    }

    fn set_effects(&mut self, effects: Effects, cx: &mut Context<Self>) {
        self.playback.set_effects(effects);
        if let Some(next) = self.playback.next_source().cloned() {
            let effects = self.effects_for(&next, cx);
            self.playback.set_next_effects(effects);
        }
        cx.notify();
    }

    /// The effects `source` opens with in place of this file: its own, and
    /// those that are on now.
    pub(super) fn effects_for(&self, source: &Source, cx: &App) -> Effects {
        self.kept_of(source, cx).effects.or(self.effects())
    }
}

#[cfg(test)]
#[path = "tests/effects.rs"]
mod tests;
