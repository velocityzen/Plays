//! Commands for the equalizer of a block (`block.audio.equalizer.`), and for
//! its presets.

use gpui::App;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Switch, done};
use crate::api::Error;
use crate::api::args::{Arg, Kind};
use crate::api::registry::{Args, Outcome, Scope, Spec};
use crate::api::target;
use crate::equalizer::{self, Preset};
use crate::player_window::all::Blocks;
use crate::settings::{Save, Settings};
use media::{BANDS, Bands};

/// The name of each band in the commands: its frequency in Hz.
pub const BAND_HERTZ: [&str; BANDS] = [
    "31", "62", "125", "250", "500", "1000", "2000", "4000", "8000", "16000",
];

const BAND: &[Arg] = &[
    Arg::required(
        "band",
        Kind::Choice(|| BAND_HERTZ.to_vec()),
        "The band, by its frequency in Hz.",
    ),
    Arg::required(
        "gain",
        Kind::Number {
            min: -12.0,
            max: Some(12.0),
        },
        "How much louder the band is, in decibels, from -12 to 12.",
    ),
];
const PRESET: &[Arg] = &[Arg::required(
    "preset",
    Kind::Text,
    "The name of the preset, such as Bass Boost.",
)];
const NAME: &[Arg] = &[Arg::required(
    "name",
    Kind::Text,
    "The name for the preset.",
)];

/// Other words for the equalizer, to find its commands by.
const EQUALIZER: &[&str] = &["eq", "bass", "treble", "tone", "bands", "sound"];

/// The commands for the equalizer.
pub const COMMANDS: &[Spec] = &[
    Spec::block(
        "block.audio.equalizer.toggle",
        "Equalizer",
        "Change the sound as the bands of the equalizer say, or play it as it is. Plays keeps the \
         bands with the file, also while the equalizer is off.",
        |block, _, cx| block.turn_equalizer(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&["block.audio.equalizer.on", "block.audio.equalizer.off"])
    .keywords(EQUALIZER)
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| json!(block.effects().equalizer.on))
    })
    .in_window_by(
        "Turn on the equalizer of every file in {window}, unless it is on for all of them. If it \
         is, turn it off.",
        |blocks, cx| blocks.turn_equalizer(|on| Switch::Toggle.turn(on), cx),
    ),
    Spec::block(
        "block.audio.equalizer.on",
        "Start Equalizer",
        "Change the sound as the bands of the equalizer say, unless it is on already.",
        |block, _, cx| block.turn_equalizer(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.audio.equalizer.on"])
    .keywords(EQUALIZER)
    .in_window_by(
        "Change the sound of every file in {window} as the bands of its equalizer say.",
        |blocks, cx| blocks.turn_equalizer(|on| Switch::On.turn(on), cx),
    ),
    Spec::block(
        "block.audio.equalizer.off",
        "Stop Equalizer",
        "Play the sound without the equalizer, unless it is off already.",
        |block, _, cx| block.turn_equalizer(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.audio.equalizer.off"])
    .keywords(EQUALIZER)
    .in_window_by(
        "Play every file in {window} without the equalizer.",
        |blocks, cx| blocks.turn_equalizer(|on| Switch::Off.turn(on), cx),
    ),
    Spec::block_with(
        "block.audio.equalizer.set_preset",
        "Equalizer Preset",
        "Set all bands of the equalizer as a preset says, and turn the equalizer on.",
        PRESET,
        |args, block, _, cx| {
            let preset = named(args, cx)?;
            block.set_equalizer_preset(&preset, cx);
            done()
        },
    )
    .tells(&["block.audio.equalizer_changed", "block.audio.equalizer.on"])
    .keywords(EQUALIZER)
    .state(|target, cx| {
        target::read_block(target, cx, |block, cx| {
            json!(preset_name(block.effects().equalizer.bands, cx))
        })
    })
    .in_window_with(
        "Set all bands of the equalizer of every file in {window} as a preset says, and turn each \
         equalizer on.",
        set_preset_of_each,
    ),
    Spec::block_with(
        "block.audio.equalizer.set_band",
        "Equalizer Band",
        "Make one band of the sound louder or quieter, and turn the equalizer on.",
        BAND,
        |args, block, _, cx| {
            let (index, gain) = band(args)?;
            block.set_equalizer_band(index, gain, cx);
            done()
        },
    )
    .tells(&["block.audio.equalizer_changed", "block.audio.equalizer.on"])
    .keywords(EQUALIZER)
    .in_window_with(
        "Make one band of the sound of every file in {window} louder or quieter, and turn each \
         equalizer on.",
        set_band_of_each,
    ),
    Spec::block_with(
        "block.audio.equalizer.save_preset",
        "Save Equalizer Preset",
        "Save the bands of the equalizer as a preset of your own. This replaces your preset with \
         the same name.",
        NAME,
        |args, block, _, cx| {
            let NameArgs { name } = args.read()?;
            let name = equalizer::own_name(&name).map_err(Error::failed)?;
            save(&name, block.effects().equalizer.bands, cx);
            done()
        },
    )
    .tells(&["app.settings.changed"])
    .keywords(EQUALIZER),
    Spec::app_with(
        "app.equalizer.delete_preset",
        "Delete Equalizer Preset",
        "Delete an equalizer preset of your own. The files that use it keep their bands.",
        PRESET,
        |args, cx| {
            let preset = named(args, cx)?;
            if !preset.own {
                let message = format!("“{}” comes with Plays, so it stays", preset.name);
                return Err(Error::failed(message));
            }
            Settings::update(cx, Save::Now, |settings| {
                settings.equalizer_presets.remove(&preset.name);
                settings.equalizer.take_if(|name| *name == preset.name);
            });
            done()
        },
    )
    .tells(&["app.settings.changed"])
    .keywords(EQUALIZER),
    Spec::query(
        "app.equalizer.ls",
        "List Equalizer Presets",
        "List the presets of the equalizer.",
        Scope::App,
        "[{name, bands, own}]: each preset, with the gain of each band in decibels from 31 Hz to \
         16 kHz. `own` is true for a preset that you saved.",
        |_, _, cx| {
            let presets = equalizer::presets(&cx.global::<Settings>().equalizer_presets);
            let listed = presets.into_iter().map(
                |preset| json!({"name": preset.name, "bands": preset.bands, "own": preset.own}),
            );
            Ok(Value::from_iter(listed))
        },
    )
    .keywords(EQUALIZER),
];

#[derive(Deserialize)]
struct BandArgs {
    band: String,
    gain: f64,
}

#[derive(Deserialize)]
struct PresetArgs {
    preset: String,
}

#[derive(Deserialize)]
struct NameArgs {
    name: String,
}

/// The index of the band that `args` name, checked already to be one, and its
/// gain.
fn band(args: Args) -> Result<(usize, f32), Error> {
    let BandArgs { band, gain } = args.read()?;
    let index = BAND_HERTZ
        .iter()
        .position(|&hertz| hertz == band)
        .unwrap_or(0);
    #[expect(clippy::cast_possible_truncation, reason = "-12 to 12")]
    Ok((index, gain as f32))
}

/// The preset that `args` name.
fn named(args: Args, cx: &App) -> Result<Preset, Error> {
    let PresetArgs { preset } = args.read()?;
    equalizer::preset(&preset, &cx.global::<Settings>().equalizer_presets)
        .ok_or_else(|| Error::not_found("equalizer preset", preset))
}

/// The name of the preset with these `bands`, if there's one.
fn preset_name(bands: Bands, cx: &App) -> Option<String> {
    equalizer::preset_of(bands, &cx.global::<Settings>().equalizer_presets)
        .map(|preset| preset.name)
}

/// Keep `bands` as the user's preset `name`, in place of one named so but for
/// upper and lower case.
fn save(name: &str, bands: Bands, cx: &mut App) {
    Settings::update(cx, Save::Now, |settings| {
        let presets = &mut settings.equalizer_presets;
        presets.retain(|own, _| own.to_lowercase() != name.to_lowercase());
        presets.insert(name.to_owned(), bands);
    });
}

fn set_preset_of_each(args: Args, blocks: &Blocks, cx: &mut App) -> Outcome {
    let preset = named(args, cx)?;
    blocks.each_with_sound(cx, |block, cx| block.set_equalizer_preset(&preset, cx));
    done()
}

fn set_band_of_each(args: Args, blocks: &Blocks, cx: &mut App) -> Outcome {
    let (index, gain) = band(args)?;
    blocks.each_with_sound(cx, |block, cx| block.set_equalizer_band(index, gain, cx));
    done()
}

#[cfg(test)]
#[path = "tests/equalizer.rs"]
mod tests;
