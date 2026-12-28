//! The sound effects of a block, which each file keeps.

use gpui::{App, Context, PathPromptOptions};

use super::Block;
use crate::equalizer::{self, BAND_NAMES, BlockEqualizer, OwnPresets, Preset};
use crate::progress::Kept;
use crate::settings::Settings;
use media::loudness::loudness_gain;
use media::{Bands, Effects, Equalizer, Source};

/// The effects that a new block starts with, as Settings say, but for the
/// equalizer, which is not only for new blocks.
fn as_set(cx: &App) -> Effects {
    Effects {
        same_loudness: cx.global::<Settings>().same_loudness,
        ..Effects::default()
    }
}

/// The effects that a file opens with in a new block, given what was `kept`
/// of it.
pub(super) fn opened_with(kept: &Kept, cx: &App) -> Effects {
    Effects {
        equalizer: kept.equalizer.applied(cx.global::<Settings>().equalizer),
        ..kept.effects.unwrap_or_else(|| as_set(cx))
    }
}

/// What to keep of `effects` for their file, beside its equalizer: nothing,
/// where Settings start new blocks with them.
pub(super) fn to_keep(effects: Effects, cx: &App) -> Option<Effects> {
    let effects = Effects {
        equalizer: Equalizer::default(),
        ..effects
    };
    Some(effects).filter(|&effects| effects != as_set(cx))
}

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
        if self.has_sound_to_change(cx) {
            let on = turn(self.effects().night_mode);
            self.switch_effect("Night mode", on, |effects| &mut effects.night_mode, cx);
        }
    }

    /// Turns the same loudness for every file on or off, and shows a note.
    ///
    /// `turn` gets the current state and returns the new one. If the block has
    /// no sound, a note says so and nothing changes.
    pub fn turn_same_loudness(&mut self, turn: impl FnOnce(bool) -> bool, cx: &mut Context<Self>) {
        if self.has_sound_to_change(cx) {
            let on = turn(self.effects().same_loudness);
            self.switch_effect(
                "Same loudness",
                on,
                |effects| &mut effects.same_loudness,
                cx,
            );
        }
    }

    /// Returns `true` if the block plays sound whose pauses can play faster. A
    /// live stream comes no faster than it plays.
    pub fn can_skip_silence(&self) -> bool {
        let player = self.playback.local();
        player.has_audio() && !player.is_live()
    }

    /// Turns skip silence on or off, and shows a note.
    ///
    /// `turn` gets the current state and returns the new one. If the block has
    /// no sound, or plays a live stream, a note says so and skip silence does
    /// not turn on.
    pub fn turn_skip_silence(&mut self, turn: impl FnOnce(bool) -> bool, cx: &mut Context<Self>) {
        let on = turn(self.effects().skip_silence);
        // One on since the file before still turns off.
        if on && !self.can_skip_silence() {
            if self.has_sound_to_change(cx) {
                self.note("A live stream can't skip silence", cx);
            }
            return;
        }
        self.switch_effect("Skip silence", on, |effects| &mut effects.skip_silence, cx);
    }

    /// Returns the equalizer of the block, which can be the one in Settings.
    ///
    /// [`effects`](Self::effects) has the one that plays.
    pub fn equalizer(&self) -> BlockEqualizer {
        self.equalizer
    }

    /// Turns the equalizer on or off for this block, and shows a note. Its
    /// bands stay. See [`BlockEqualizer::turned`].
    ///
    /// `turn` gets the current state and returns the new one. If the block has
    /// no sound, a note says so and nothing changes.
    pub fn turn_equalizer(&mut self, turn: impl FnOnce(bool) -> bool, cx: &mut Context<Self>) {
        if self.has_sound_to_change(cx) {
            let on = turn(self.effects().equalizer.on);
            let settings = cx.global::<Settings>().equalizer;
            self.set_equalizer(self.equalizer.turned(on, settings), cx);
            self.note_change(format!("Equalizer {}", if on { "on" } else { "off" }), cx);
        }
    }

    /// Gives the block the equalizer in Settings in place of its own, and
    /// shows a note.
    ///
    /// If the block has no sound, a note says so and nothing changes.
    pub fn use_settings_equalizer(&mut self, cx: &mut Context<Self>) {
        if self.has_sound_to_change(cx) {
            self.set_equalizer(BlockEqualizer::default(), cx);
            self.note_change("Equalizer as in Settings", cx);
        }
    }

    /// Plays with the equalizer in Settings as it is now, without a note. A
    /// block that has one of its own keeps that.
    pub fn follow_settings_equalizer(&mut self, cx: &mut Context<Self>) {
        let settings = cx.global::<Settings>().equalizer;
        if self.equalizer.applied(settings) != self.effects().equalizer {
            self.set_equalizer(self.equalizer, cx);
        }
    }

    /// Have `equalizer`, and play with it.
    fn set_equalizer(&mut self, equalizer: BlockEqualizer, cx: &mut Context<Self>) {
        self.equalizer = equalizer;
        let effects = Effects {
            equalizer: equalizer.applied(cx.global::<Settings>().equalizer),
            ..self.effects()
        };
        self.set_effects(effects, cx);
    }

    /// Sets the bands of the equalizer as `preset` says, turns the equalizer
    /// on, and shows a note.
    ///
    /// If the block has no sound, a note says so and nothing changes.
    pub fn set_equalizer_preset(&mut self, preset: &Preset, cx: &mut Context<Self>) {
        self.set_bands(preset.bands, format!("Equalizer: {}", preset.name), cx);
    }

    /// Asks the user for a file with a preset, adds it to the presets of the
    /// user, and sets the equalizer as it says. If the file has no preset, a
    /// note says so.
    pub fn ask_for_equalizer_preset(&mut self, cx: &mut Context<Self>) {
        if !self.has_sound_to_change(cx) {
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Load".into()),
        });
        cx.spawn(async move |this, cx| {
            let path = paths.await.ok()?.ok()??.into_iter().next()?;
            this.update(cx, |block, cx| match OwnPresets::add_file(&path, cx) {
                Ok(preset) => block.set_equalizer_preset(&preset, cx),
                Err(why) => block.note(why, cx),
            })
            .ok()
        })
        .detach();
    }

    /// Sets the gain of the band at `index` in decibels, turns the equalizer
    /// on, and shows a note.
    ///
    /// If the block has no sound, a note says so and nothing changes.
    ///
    /// # Panics
    ///
    /// Panics if `index` is not below [`BANDS`](media::BANDS).
    pub fn set_equalizer_band(&mut self, index: usize, gain: f32, cx: &mut Context<Self>) {
        let bands = self.effects().equalizer.bands.with_gain(index, gain);
        let gain = equalizer::gain_label(bands.gains()[index]);
        self.set_bands(bands, format!("{}: {gain}", BAND_NAMES[index]), cx);
    }

    fn set_bands(&mut self, bands: Bands, note: String, cx: &mut Context<Self>) {
        if !self.has_sound_to_change(cx) {
            return;
        }
        self.set_equalizer(BlockEqualizer::On { bands }, cx);
        self.note_change(note, cx);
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
        let on = turn(self.effects().dialogue_boost);
        // One on since the file before still turns off.
        if on && !self.has_center_channel() {
            if self.has_sound_to_change(cx) {
                self.note("No center channel", cx);
            }
            return;
        }
        self.switch_effect(
            "Dialogue boost",
            on,
            |effects| &mut effects.dialogue_boost,
            cx,
        );
    }

    /// Whether the effects that are on change the sound that plays, other than
    /// its pauses.
    pub(super) fn changes_sound(&self) -> bool {
        let effects = self.effects();
        let player = self.playback.local();
        let loudness = player.info().and_then(|info| info.loudness());
        let one = effects.night_mode
            || effects.equalizer.heard() != Bands::FLAT
            || (effects.dialogue_boost && self.has_center_channel())
            || (effects.same_loudness && loudness.is_some_and(|loud| loudness_gain(loud) != 1.0));
        one && player.has_audio()
    }

    /// Whether there's sound for an effect to change: if not, a note says so.
    fn has_sound_to_change(&mut self, cx: &mut Context<Self>) -> bool {
        let has_audio = self.playback.local().has_audio();
        if !has_audio {
            self.note("No audio", cx);
        }
        has_audio
    }

    /// Turn the `effect` called `name` on or off, with a note.
    fn switch_effect(
        &mut self,
        name: &str,
        on: bool,
        effect: impl FnOnce(&mut Effects) -> &mut bool,
        cx: &mut Context<Self>,
    ) {
        let mut effects = self.effects();
        *effect(&mut effects) = on;
        self.set_effects(effects, cx);
        self.note_change(format!("{name} {}", if on { "on" } else { "off" }), cx);
    }

    /// Set the effects, here, on the device it casts to, and for the file
    /// opened ahead.
    pub(super) fn set_effects(&mut self, effects: Effects, cx: &mut Context<Self>) {
        self.playback.set_effects(effects);
        self.send_cast_effects(cx);
        if let Some(next) = self.playback.next_source().cloned() {
            let effects = self.effects_for(&next, cx);
            self.playback.set_next_effects(effects);
            self.playback.give_next_again();
        }
        cx.notify();
    }

    /// The effects `source` opens with in place of this file: its own, and
    /// those that are on now.
    pub(super) fn effects_for(&self, source: &Source, cx: &App) -> Effects {
        let effects = match self.kept_of(source, cx).effects {
            Some(own) => own.or(self.effects()),
            None => self.effects(),
        };
        let settings = cx.global::<Settings>().equalizer;
        Effects {
            equalizer: self.equalizer_for(source, cx).applied(settings),
            ..effects
        }
    }

    /// The equalizer `source` opens with in place of this file.
    pub(super) fn equalizer_for(&self, source: &Source, cx: &App) -> BlockEqualizer {
        self.kept_of(source, cx).equalizer.or(self.equalizer)
    }
}

#[cfg(test)]
#[path = "tests/effects.rs"]
pub(super) mod tests;
