//! Commands for the equalizer of a block (`block.audio.equalizer.`), and for
//! its presets (`app.equalizer.`).

use std::io;
use std::path::{Path, PathBuf};

use gpui::App;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Switch, done, no_full_path};
use crate::api::Error;
use crate::api::args::{Arg, Kind};
use crate::api::registry::{Args, Outcome, Scope, Spec};
use crate::api::target::{self, Target};
use crate::block::turn_equalizer_window;
use crate::equalizer::{self, Preset, Presets};
use crate::player_window::all::Blocks;
use crate::settings::Settings;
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
const FILE: &[Arg] =
    &[Arg::required("path", Kind::Text, "The path of the file with the preset.").path()];
const FILE_OR_ASK: &[Arg] = &[Arg::optional(
    "path",
    Kind::Text,
    "The path of the file with the preset. With none, you pick the file in a dialog.",
)
.path()];

/// Other words for the equalizer, to find its commands by.
const EQUALIZER: &[&str] = &["eq", "bass", "treble", "tone", "bands", "sound"];
/// Other words for the files with presets.
const FILES: &[&str] = &[
    "eq",
    "apo",
    "autoeq",
    "import",
    "open",
    "headphones",
    "file",
];

/// The commands for the equalizer.
pub const COMMANDS: &[Spec] = &[
    Spec::block(
        "block.audio.equalizer.toggle",
        "Equalizer",
        "Change the sound as the bands of the equalizer say, or play it as it is, also without the \
         equalizer in Settings. Plays keeps the bands with the file, also while the equalizer is \
         off.",
        |block, _, cx| block.turn_equalizer(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&["block.audio.equalizer.on", "block.audio.equalizer.off"])
    .keywords(EQUALIZER)
    .keys(&["secondary-alt-e"])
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
    Spec::block(
        "block.audio.equalizer.use_settings",
        "Equalizer as in Settings",
        "Play the block with the equalizer in Settings, and forget the bands of its own. A block \
         does so until you change its equalizer.",
        |block, _, cx| block.use_settings_equalizer(cx),
    )
    .tells(&[
        "block.audio.equalizer_changed",
        "block.audio.equalizer.on",
        "block.audio.equalizer.off",
    ])
    .keywords(EQUALIZER)
    .in_window_by(
        "Play every file in {window} with the equalizer in Settings, and forget the bands of its \
         own.",
        |blocks, cx| blocks.use_settings_equalizer(cx),
    ),
    Spec::block_with(
        "block.audio.equalizer.set_preset",
        "Equalizer Preset",
        "Set all bands of the block's equalizer as a preset says, and turn it on. The block then no \
         longer uses the equalizer in Settings.",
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
        "Make one band of the sound louder or quieter, and turn the block's equalizer on. The block \
         then no longer uses the equalizer in Settings.",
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
        "Save the bands of the equalizer as a preset. This replaces the preset with the same name.",
        NAME,
        |args, block, _, cx| {
            let NameArgs { name } = args.read()?;
            let name = equalizer::valid_name(&name).map_err(Error::failed)?;
            let bands = block.effects().equalizer.bands;
            Presets::save(&name, bands, cx).map_err(failed("save"))?;
            done()
        },
    )
    .tells(&["app.equalizer.presets_changed"])
    .keywords(EQUALIZER),
    Spec::block_with(
        "block.audio.equalizer.load_preset",
        "Load Equalizer Preset…",
        "Copy the preset in a file to your presets, set all bands of the equalizer as it \
         says, and turn the equalizer on. The file can be one of Equalizer APO, whose text format \
         many programs write, of Winamp (.eqf), of foobar2000 (.feq), or of EasyEffects (.json). \
         With no path, Plays asks for one.",
        FILE_OR_ASK,
        |args, block, _, cx| {
            let command = args.command;
            let OptionalPathArgs { path } = args.read()?;
            match path {
                Some(path) => {
                    let preset = add_file(command, &path, cx)?;
                    block.set_equalizer_preset(&preset, cx);
                }
                None => block.ask_for_equalizer_preset(cx),
            }
            done()
        },
    )
    .tells(&[
        "app.equalizer.presets_changed",
        "block.audio.equalizer_changed",
        "block.audio.equalizer.on",
    ])
    .keywords(FILES),
    Spec::custom(
        "block.audio.equalizer.window.toggle",
        "Show/Hide Equalizer Window",
        "Show the block's equalizer window beside the window that the block is in, or close it. \
         There you can set each band, and pick, save, load and delete presets.",
        Scope::Block,
        |_, target, cx| turn_window(Switch::Toggle, target, cx),
    )
    .tells(&[
        "block.audio.equalizer.window.on",
        "block.audio.equalizer.window.off",
    ])
    .keywords(EQUALIZER)
    .keys(&["secondary-e"])
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| json!(block.shows_equalizer_window()))
    }),
    Spec::custom(
        "block.audio.equalizer.window.on",
        "Show Equalizer Window",
        "Show the block's equalizer window beside the window that the block is in. There you can \
         set each band, and pick, save, load and delete presets. If it is open already, it comes \
         to the front.",
        Scope::Block,
        |_, target, cx| turn_window(Switch::On, target, cx),
    )
    .tells(&["block.audio.equalizer.window.on"])
    .keywords(EQUALIZER),
    Spec::custom(
        "block.audio.equalizer.window.off",
        "Close Equalizer Window",
        "Close the block's equalizer window, unless it is closed already.",
        Scope::Block,
        |_, target, cx| turn_window(Switch::Off, target, cx),
    )
    .tells(&["block.audio.equalizer.window.off"])
    .keywords(EQUALIZER),
    Spec::app_with(
        "app.equalizer.save_preset",
        "Save Equalizer Preset of Settings",
        "Save the bands of the equalizer in Settings as a preset. This replaces the preset with \
         the same name.",
        NAME,
        |args, cx| {
            let NameArgs { name } = args.read()?;
            let name = equalizer::valid_name(&name).map_err(Error::failed)?;
            let bands = cx.global::<Settings>().equalizer.bands;
            Presets::save(&name, bands, cx).map_err(failed("save"))?;
            done()
        },
    )
    .tells(&["app.equalizer.presets_changed"])
    .keywords(EQUALIZER),
    Spec::app_with(
        "app.equalizer.load_preset",
        "Add Equalizer Preset File",
        "Copy the preset in a file to your presets. The file can be one of Equalizer APO, \
         whose text format many programs write, of Winamp (.eqf), of foobar2000 (.feq), or of \
         EasyEffects (.json).",
        FILE,
        |args, cx| {
            let command = args.command;
            let PathArgs { path } = args.read()?;
            Ok(json!(add_file(command, &path, cx)?.name))
        },
    )
    .tells(&["app.equalizer.presets_changed"])
    .keywords(FILES)
    .returns(
        "The name of the preset: the name of the file, with a number if you have a different \
         preset with that name.",
    ),
    Spec::app_with(
        "app.equalizer.delete_preset",
        "Delete Equalizer Preset",
        "Delete an equalizer preset. The files that use it keep their bands.",
        PRESET,
        |args, cx| {
            let preset = named(args, cx)?;
            Presets::delete(&preset.name, cx).map_err(failed("delete"))?;
            done()
        },
    )
    .tells(&["app.equalizer.presets_changed"])
    .keywords(EQUALIZER),
    Spec::app_with(
        "app.equalizer.add_default_presets",
        "Add Default Equalizer Presets",
        "Add the equalizer presets that Plays comes with and that are missing, for example \
         because you deleted them. Your presets with the same names stay as they are.",
        &[],
        |_, cx| {
            let failed =
                |err: io::Error| Error::failed(format!("Can't add the default presets: {err}"));
            Presets::add_defaults(cx).map_err(failed)?;
            done()
        },
    )
    .tells(&["app.equalizer.presets_changed"])
    .keywords(EQUALIZER),
    Spec::app_with(
        "app.equalizer.reveal_presets",
        "Show Equalizer Preset Files",
        "Show the folder with your equalizer presets in the file manager of the system. Each \
         preset is a text file of Equalizer APO, and each such file that you put there is a preset.",
        &[],
        |_, cx| {
            let folder = Presets::folder(cx).map_err(failed("show"))?;
            // gpui's test platform can't.
            #[cfg(not(test))]
            cx.reveal_path(&folder);
            Ok(json!(folder.display().to_string()))
        },
    )
    .keywords(FILES)
    .returns("The path of the folder."),
    Spec::query(
        "app.equalizer.ls",
        "List Equalizer Presets",
        "List the presets of the equalizer.",
        Scope::App,
        "[{name, bands}]: each preset, with the gain of each band in decibels from 31 Hz to 16 kHz.",
        |_, _, cx| {
            Presets::refresh(cx);
            let presets = Presets::of(cx).iter();
            let listed = presets.map(|(name, bands)| json!({"name": name, "bands": bands}));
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

#[derive(Deserialize)]
struct PathArgs {
    path: PathBuf,
}

#[derive(Deserialize)]
struct OptionalPathArgs {
    path: Option<PathBuf>,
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
fn named(args: Args, cx: &mut App) -> Result<Preset, Error> {
    let PresetArgs { preset } = args.read()?;
    Presets::refresh(cx);
    (Presets::of(cx).named(&preset)).ok_or_else(|| Error::not_found("equalizer preset", preset))
}

/// The name of the preset with these `bands`, if there's one.
fn preset_name(bands: Bands, cx: &App) -> Option<String> {
    (Presets::of(cx).with_bands(bands)).map(|preset| preset.name)
}

/// Copy the file at `path`, which `command` got, to the presets.
fn add_file(command: &'static str, path: &Path, cx: &mut App) -> Result<Preset, Error> {
    if !path.is_absolute() {
        return Err(no_full_path(command, path));
    }
    Presets::add_file(path, cx).map_err(Error::failed)
}

/// The error of a file of a preset that can't be `done` to what's asked.
fn failed(done: &'static str) -> impl FnOnce(io::Error) -> Error {
    move |err| Error::failed(format!("Can't {done} the preset: {err}"))
}

/// Open or close the window of the block that `target` names.
fn turn_window(switch: Switch, target: &Target, cx: &mut App) -> Outcome {
    let (window, block) = target::block(target, cx)?;
    turn_equalizer_window(&block, window.into(), |open| switch.turn(open), cx);
    done()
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
