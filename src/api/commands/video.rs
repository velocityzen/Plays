//! `video`: a block's picture: its track, how it's turned, shaped,
//! cropped and fitted in the block, and a screenshot of it; and every
//! block's in a window, or in every window.

use gpui::App;
use serde::Deserialize;
use serde_json::json;

use super::{done, select_track, select_tracks};
use crate::api::args::{Arg, Kind};
use crate::api::registry::{Args, Outcome, Spec};
use crate::api::target;
use crate::api::{Error, Run};
use crate::block::Block;
use crate::block::framing::{ASPECT_RATIOS, CROPS, Ratio};
use crate::media::picture::Tone;
use crate::media::tracks::TrackKind;
use crate::player_window::all::Players;
use crate::settings::VideoFit;

pub const COMMANDS: &[Spec] = &[
    Spec::block(
        "block.video.next_track",
        "Next Video Track",
        "Show the file's next video track, the first after the last.",
        |player, _, cx| player.next_track(TrackKind::Video, cx),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["angle", "stream"])
    .keys(&["v"]),
    Spec::block(
        "block.video.previous_track",
        "Previous Video Track",
        "Show the file's video track before this one, the last before the first.",
        |player, _, cx| player.previous_track(TrackKind::Video, cx),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["angle", "stream"])
    .keys(&["shift-v"]),
    Spec::block_with(
        "block.video.select_track",
        "Pick Video Track",
        "Show one of the file's video tracks.",
        TRACK,
        |args, player, _, cx| select_track(args, TrackKind::Video, player, cx),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["angle", "stream"]),
    Spec::block(
        "block.video.rotate_right",
        "Rotate Right",
        "Turn the picture a quarter turn clockwise.",
        |player, _, cx| player.rotate(1, cx),
    )
    .keywords(&["turn", "clockwise", "orientation"])
    .keys(&["secondary-r"]),
    Spec::block(
        "block.video.rotate_left",
        "Rotate Left",
        "Turn the picture a quarter turn counterclockwise.",
        |player, _, cx| player.rotate(-1, cx),
    )
    .keywords(&["turn", "counterclockwise", "orientation"])
    .keys(&["secondary-l"]),
    Spec::block(
        "block.video.flip_horizontally",
        "Flip Horizontally",
        "Mirror the picture left to right.",
        |player, _, cx| player.flip_horizontally(cx),
    )
    .keywords(&["mirror"])
    .keys(&["secondary-shift-h"]),
    Spec::block(
        "block.video.flip_vertically",
        "Flip Vertically",
        "Turn the picture upside down, mirrored.",
        |player, _, cx| player.flip_vertically(cx),
    )
    .keywords(&["mirror", "upside down"])
    .keys(&["secondary-shift-v"]),
    Spec::block(
        "block.video.next_aspect_ratio",
        "Next Aspect Ratio",
        "Show the picture at the next aspect ratio, then as the file is.",
        |player, _, cx| player.next_aspect_ratio(cx),
    )
    .keywords(&["shape", "stretch"])
    .keys(&["x"]),
    Spec::block(
        "block.video.previous_aspect_ratio",
        "Previous Aspect Ratio",
        "Show the picture at the aspect ratio before this one, as the file is before the first.",
        |player, _, cx| player.previous_aspect_ratio(cx),
    )
    .keywords(&["shape", "stretch"])
    .keys(&["shift-x"]),
    Spec::block_with(
        "block.video.set_aspect_ratio",
        "Aspect Ratio",
        "Show the picture at an aspect ratio, or as the file is.",
        ASPECT,
        |args, player, _, cx| {
            player.set_aspect_ratio(aspect(args)?, cx);
            done()
        },
    )
    .keywords(&["shape", "stretch"])
    .state(|target, cx| {
        target::read_block(target, cx, |player, _| {
            json!(player.adjustments().aspect.map(|ratio| ratio.name))
        })
    }),
    Spec::block(
        "block.video.next_crop",
        "Next Crop",
        "Crop the picture to the next shape, then not at all.",
        |player, _, cx| player.next_crop(cx),
    )
    .keywords(&["cut", "black bars", "zoom"])
    .keys(&["c"]),
    Spec::block(
        "block.video.previous_crop",
        "Previous Crop",
        "Crop the picture to the shape before this one, not at all before the first.",
        |player, _, cx| player.previous_crop(cx),
    )
    .keywords(&["cut", "black bars", "zoom"])
    .keys(&["shift-c"]),
    Spec::block_with(
        "block.video.set_crop",
        "Crop",
        "Crop the picture to a shape, or not at all.",
        CROP,
        |args, player, _, cx| {
            player.set_crop(crop(args)?, cx);
            done()
        },
    )
    .keywords(&["cut", "black bars", "zoom"])
    .state(|target, cx| {
        target::read_block(target, cx, |player, _| {
            json!(player.adjustments().crop.map(|ratio| ratio.name))
        })
    }),
    Spec::block(
        "block.video.reset_picture",
        "Reset Picture",
        "Show the picture as the file is: not turned, flipped, reshaped or cropped, and fitted or filling the block as Settings say.",
        |player, _, cx| player.reset_picture(cx),
    )
    .keywords(&["undo", "original"])
    .keys(&["secondary-0"]),
    Spec::block(
        "block.video.take_screenshot",
        "Take Screenshot",
        "Save the frame showing as a file, and say where it went.",
        |player, window, cx| player.take_screenshot(window, cx),
    )
    .keywords(&["capture", "image", "frame", "snapshot"])
    .keys(&["z"]),
    Spec::block(
        "block.video.next_tone_mapping",
        "Next Tone Mapping",
        "Fit HDR to the screen by the next curve: the video's own, then each of Plays' in turn.",
        |player, _, cx| player.next_tone_mapping(cx),
    )
    .keywords(TONE_MAPPING)
    .keys(&["b"]),
    Spec::block(
        "block.video.previous_tone_mapping",
        "Previous Tone Mapping",
        "Fit HDR to the screen by the curve before: Plays' in turn back to the video's own.",
        |player, _, cx| player.previous_tone_mapping(cx),
    )
    .keywords(TONE_MAPPING)
    .keys(&["shift-b"]),
    Spec::block_with(
        "block.video.set_tone_mapping",
        "Tone Mapping",
        "Fit HDR to the screen by the video's own curves, where it has them, or by one of Plays'.",
        TONE,
        |args, player, _, cx| {
            player.set_tone(tone(args)?, cx);
            done()
        },
    )
    .keywords(TONE_MAPPING)
    .state(|target, cx| {
        target::read_block(target, cx, |player, _| json!(player.tone().key()))
    }),
    Spec::blocks(
        "window.video.next_track",
        "Next Video Track in Window",
        "Show the next video track of every file in the window, the first after the last.",
        |players, cx| players.each(cx, |player, cx| player.next_track(TrackKind::Video, cx)),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["every", "all", "angle", "stream"]),
    Spec::blocks(
        "window.video.previous_track",
        "Previous Video Track in Window",
        "Show the video track before this one of every file in the window, the last before the first.",
        |players, cx| players.each(cx, |player, cx| player.previous_track(TrackKind::Video, cx)),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["every", "all", "angle", "stream"]),
    Spec::blocks_with(
        "window.video.select_track",
        "Pick Video Track in Window",
        "Show a video track of every file in the window that has it.",
        TRACK,
        |args, players, cx| select_tracks(args, TrackKind::Video, players, cx),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["every", "all", "angle", "stream"]),
    Spec::blocks(
        "window.video.rotate_right",
        "Rotate Right in Window",
        "Turn the picture of every file in the window a quarter turn clockwise.",
        |players, cx| players.each(cx, |player, cx| player.rotate(1, cx)),
    )
    .keywords(&["every", "all", "turn", "clockwise", "orientation"]),
    Spec::blocks(
        "window.video.rotate_left",
        "Rotate Left in Window",
        "Turn the picture of every file in the window a quarter turn counterclockwise.",
        |players, cx| players.each(cx, |player, cx| player.rotate(-1, cx)),
    )
    .keywords(&["every", "all", "turn", "counterclockwise", "orientation"]),
    Spec::blocks(
        "window.video.flip_horizontally",
        "Flip Horizontally in Window",
        "Mirror the picture of every file in the window left to right.",
        |players, cx| players.each(cx, |player, cx| player.flip_horizontally(cx)),
    )
    .keywords(&["every", "all", "mirror"]),
    Spec::blocks(
        "window.video.flip_vertically",
        "Flip Vertically in Window",
        "Turn the picture of every file in the window upside down, mirrored.",
        |players, cx| players.each(cx, |player, cx| player.flip_vertically(cx)),
    )
    .keywords(&["every", "all", "mirror", "upside down"]),
    Spec::blocks(
        "window.video.next_aspect_ratio",
        "Next Aspect Ratio in Window",
        "Show the picture of every file in the window at its next aspect ratio, then as the file is.",
        |players, cx| players.each(cx, Block::next_aspect_ratio),
    )
    .keywords(&["every", "all", "shape", "stretch"]),
    Spec::blocks(
        "window.video.previous_aspect_ratio",
        "Previous Aspect Ratio in Window",
        "Show the picture of every file in the window at the aspect ratio before its own, as the file is before the first.",
        |players, cx| players.each(cx, Block::previous_aspect_ratio),
    )
    .keywords(&["every", "all", "shape", "stretch"]),
    Spec::blocks_with(
        "window.video.set_aspect_ratio",
        "Aspect Ratio in Window",
        "Show the picture of every file in the window at an aspect ratio, or as the file is.",
        ASPECT,
        set_aspect_ratio_of_each,
    )
    .keywords(&["every", "all", "shape", "stretch"]),
    Spec::blocks(
        "window.video.next_crop",
        "Next Crop in Window",
        "Crop the picture of every file in the window to its next shape, then not at all.",
        |players, cx| players.each(cx, Block::next_crop),
    )
    .keywords(&["every", "all", "cut", "black bars", "zoom"]),
    Spec::blocks(
        "window.video.previous_crop",
        "Previous Crop in Window",
        "Crop the picture of every file in the window to the shape before its own, not at all before the first.",
        |players, cx| players.each(cx, Block::previous_crop),
    )
    .keywords(&["every", "all", "cut", "black bars", "zoom"]),
    Spec::blocks_with(
        "window.video.set_crop",
        "Crop in Window",
        "Crop the picture of every file in the window to a shape, or not at all.",
        CROP,
        set_crop_of_each,
    )
    .keywords(&["every", "all", "cut", "black bars", "zoom"]),
    Spec::blocks(
        "window.video.reset_picture",
        "Reset Picture in Window",
        "Show the picture of every file in the window as the file is: not turned, flipped, reshaped or cropped, and fitted or filling its block as Settings say.",
        |players, cx| players.each(cx, Block::reset_picture),
    )
    .keywords(&["every", "all", "undo", "original"]),
    Spec::blocks(
        "window.video.take_screenshot",
        "Take Screenshot in Window",
        "Save the frame showing in every file in the window as a file, and say where each went.",
        |players, cx| players.each_in_window(cx, Block::take_screenshot),
    )
    .keywords(&["every", "all", "capture", "image", "frame", "snapshot"]),
    Spec::blocks(
        "window.video.next_tone_mapping",
        "Next Tone Mapping in Window",
        "Fit the HDR of every file in the window to the screen by its next curve.",
        |players, cx| players.each(cx, Block::next_tone_mapping),
    )
    .keywords(EVERY_TONE_MAPPING),
    Spec::blocks(
        "window.video.previous_tone_mapping",
        "Previous Tone Mapping in Window",
        "Fit the HDR of every file in the window to the screen by its curve before.",
        |players, cx| players.each(cx, Block::previous_tone_mapping),
    )
    .keywords(EVERY_TONE_MAPPING),
    Spec::blocks_with(
        "window.video.set_tone_mapping",
        "Tone Mapping in Window",
        "Fit the HDR of every file in the window to the screen by its video's own curves, where it has them, or by one of Plays'.",
        TONE,
        set_tone_of_each,
    )
    .keywords(EVERY_TONE_MAPPING),
    Spec::every_block(
        "app.video.next_track",
        "Next Video Track in Every Window",
        "Show the next video track of every file in every window, the first after the last.",
        |players, cx| players.each(cx, |player, cx| player.next_track(TrackKind::Video, cx)),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["every", "all", "angle", "stream"]),
    Spec::every_block(
        "app.video.previous_track",
        "Previous Video Track in Every Window",
        "Show the video track before this one of every file in every window, the last before the first.",
        |players, cx| players.each(cx, |player, cx| player.previous_track(TrackKind::Video, cx)),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["every", "all", "angle", "stream"]),
    Spec::every_block_with(
        "app.video.select_track",
        "Pick Video Track in Every Window",
        "Show a video track of every file in every window that has it.",
        TRACK,
        |args, players, cx| select_tracks(args, TrackKind::Video, players, cx),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["every", "all", "angle", "stream"]),
    Spec::every_block(
        "app.video.rotate_right",
        "Rotate Right in Every Window",
        "Turn the picture of every file in every window a quarter turn clockwise.",
        |players, cx| players.each(cx, |player, cx| player.rotate(1, cx)),
    )
    .keywords(&["every", "all", "turn", "clockwise", "orientation"]),
    Spec::every_block(
        "app.video.rotate_left",
        "Rotate Left in Every Window",
        "Turn the picture of every file in every window a quarter turn counterclockwise.",
        |players, cx| players.each(cx, |player, cx| player.rotate(-1, cx)),
    )
    .keywords(&["every", "all", "turn", "counterclockwise", "orientation"]),
    Spec::every_block(
        "app.video.flip_horizontally",
        "Flip Horizontally in Every Window",
        "Mirror the picture of every file in every window left to right.",
        |players, cx| players.each(cx, |player, cx| player.flip_horizontally(cx)),
    )
    .keywords(&["every", "all", "mirror"]),
    Spec::every_block(
        "app.video.flip_vertically",
        "Flip Vertically in Every Window",
        "Turn the picture of every file in every window upside down, mirrored.",
        |players, cx| players.each(cx, |player, cx| player.flip_vertically(cx)),
    )
    .keywords(&["every", "all", "mirror", "upside down"]),
    Spec::every_block(
        "app.video.next_aspect_ratio",
        "Next Aspect Ratio in Every Window",
        "Show the picture of every file in every window at its next aspect ratio, then as the file is.",
        |players, cx| players.each(cx, Block::next_aspect_ratio),
    )
    .keywords(&["every", "all", "shape", "stretch"]),
    Spec::every_block(
        "app.video.previous_aspect_ratio",
        "Previous Aspect Ratio in Every Window",
        "Show the picture of every file in every window at the aspect ratio before its own, as the file is before the first.",
        |players, cx| players.each(cx, Block::previous_aspect_ratio),
    )
    .keywords(&["every", "all", "shape", "stretch"]),
    Spec::every_block_with(
        "app.video.set_aspect_ratio",
        "Aspect Ratio in Every Window",
        "Show the picture of every file in every window at an aspect ratio, or as the file is.",
        ASPECT,
        set_aspect_ratio_of_each,
    )
    .keywords(&["every", "all", "shape", "stretch"]),
    Spec::every_block(
        "app.video.next_crop",
        "Next Crop in Every Window",
        "Crop the picture of every file in every window to its next shape, then not at all.",
        |players, cx| players.each(cx, Block::next_crop),
    )
    .keywords(&["every", "all", "cut", "black bars", "zoom"]),
    Spec::every_block(
        "app.video.previous_crop",
        "Previous Crop in Every Window",
        "Crop the picture of every file in every window to the shape before its own, not at all before the first.",
        |players, cx| players.each(cx, Block::previous_crop),
    )
    .keywords(&["every", "all", "cut", "black bars", "zoom"]),
    Spec::every_block_with(
        "app.video.set_crop",
        "Crop in Every Window",
        "Crop the picture of every file in every window to a shape, or not at all.",
        CROP,
        set_crop_of_each,
    )
    .keywords(&["every", "all", "cut", "black bars", "zoom"]),
    Spec::every_block(
        "app.video.reset_picture",
        "Reset Picture in Every Window",
        "Show the picture of every file in every window as the file is: not turned, flipped, reshaped or cropped, and fitted or filling its block as Settings say.",
        |players, cx| players.each(cx, Block::reset_picture),
    )
    .keywords(&["every", "all", "undo", "original"]),
    Spec::every_block(
        "app.video.take_screenshot",
        "Take Screenshot in Every Window",
        "Save the frame showing in every file in every window as a file, and say where each went.",
        |players, cx| players.each_in_window(cx, Block::take_screenshot),
    )
    .keywords(&["every", "all", "capture", "image", "frame", "snapshot"]),
    Spec::every_block(
        "app.video.next_tone_mapping",
        "Next Tone Mapping in Every Window",
        "Fit the HDR of every file in every window to the screen by its next curve.",
        |players, cx| players.each(cx, Block::next_tone_mapping),
    )
    .keywords(EVERY_TONE_MAPPING),
    Spec::every_block(
        "app.video.previous_tone_mapping",
        "Previous Tone Mapping in Every Window",
        "Fit the HDR of every file in every window to the screen by its curve before.",
        |players, cx| players.each(cx, Block::previous_tone_mapping),
    )
    .keywords(EVERY_TONE_MAPPING),
    Spec::every_block_with(
        "app.video.set_tone_mapping",
        "Tone Mapping in Every Window",
        "Fit the HDR of every file in every window to the screen by its video's own curves, where it has them, or by one of Plays'.",
        TONE,
        set_tone_of_each,
    )
    .keywords(EVERY_TONE_MAPPING),
];

const TONE_MAPPING: &[&str] = &[
    "hdr",
    "hdr10+",
    "dolby vision",
    "curve",
    "bt.2390",
    "reinhard",
    "brightness",
    "metadata",
];

const EVERY_TONE_MAPPING: &[&str] = &[
    "every",
    "all",
    "hdr",
    "hdr10+",
    "dolby vision",
    "curve",
    "bt.2390",
    "reinhard",
    "brightness",
    "metadata",
];

/// `block.fit`, listed with the block's commands.
pub const BLOCK_FIT: Spec = Spec::block_with(
    "block.fit",
    "Fit or Fill",
    "Fit the whole picture in the block, or fill the block with it, cropping its edges.",
    FIT,
    |args, player, _, cx| {
        player.set_fit(fit(args)?, cx);
        done()
    },
)
.keywords(FILL)
.state(|target, cx| target::read_block(target, cx, |player, _| json!(player.fit().key())));

/// `block.fit.toggle`, listed with the block's commands.
pub const BLOCK_FIT_TOGGLE: Spec = Spec::block(
    "block.fit.toggle",
    "Fit/Fill",
    "Fill the block with the picture, cropping its edges, if it shows it whole; else show it whole.",
    |player, _, cx| player.set_fit(player.fit().other(), cx),
)
.keywords(FILL)
.keys(&["ctrl-\\"]);

/// `window.fit`, listed with the window's commands.
pub const WINDOW_FIT: Spec = Spec::blocks_with(
    "window.fit",
    "Fit or Fill in Window",
    "Fit the whole picture of every file in the window in its block, or fill each block with it, cropping its edges.",
    FIT,
    set_fit_of_each,
)
.keywords(EVERY_FILL);

/// `window.fit.toggle`, listed with the window's commands.
pub const WINDOW_FIT_TOGGLE: Spec = Spec::blocks(
    "window.fit.toggle",
    "Fit/Fill in Window",
    "Fill every block in the window with its picture, cropping its edges, unless all do already; else show each whole.",
    Players::toggle_fit,
)
.keywords(EVERY_FILL)
.keys(&["ctrl-|"]);

/// `app.fit`, listed with the app's commands.
pub const APP_FIT: Spec = Spec::every_block_with(
    "app.fit",
    "Fit or Fill in Every Window",
    "Fit the whole picture of every file in every window in its block, or fill each block with it, cropping its edges.",
    FIT,
    set_fit_of_each,
)
.keywords(EVERY_FILL);

/// `app.fit.toggle`, listed with the app's commands.
pub const APP_FIT_TOGGLE: Spec = Spec::every_block(
    "app.fit.toggle",
    "Fit/Fill in Every Window",
    "Fill every block in every window with its picture, cropping its edges, unless all do already; else show each whole.",
    Players::toggle_fit,
)
.keywords(EVERY_FILL);

const FILL: &[&str] = &[
    "fill",
    "scaling",
    "zoom",
    "cover",
    "letterbox",
    "black bars",
];

const EVERY_FILL: &[&str] = &[
    "every",
    "all",
    "fill",
    "scaling",
    "zoom",
    "cover",
    "letterbox",
    "black bars",
];

/// A video track to show.
const TRACK: &[Arg] = &[Arg::required(
    "number",
    Kind::Integer { min: 1 },
    "Which, from 1, as the tracks menu lists them.",
)];

/// An aspect ratio to show the picture at.
const ASPECT: &[Arg] = &[Arg::optional(
    "ratio",
    Kind::Choice(|| names(&ASPECT_RATIOS)),
    "The aspect ratio; none for the file's own.",
)];

/// A shape to crop the picture to.
const CROP: &[Arg] = &[Arg::optional(
    "crop",
    Kind::Choice(|| names(&CROPS)),
    "The shape; none for no crop.",
)];

/// How to fit the picture in the block.
const FIT: &[Arg] = &[Arg::required(
    "fit",
    Kind::Choice(|| VideoFit::ALL.map(VideoFit::key).to_vec()),
    "`fit` for the whole picture, `fill` to fill the block, cropping the picture's edges.",
)];

/// How to tone map HDR.
const TONE: &[Arg] = &[Arg::required(
    "curve",
    Kind::Choice(|| Tone::all().map(Tone::key).collect()),
    "`video` for the video's own curves, where it has them, else BT.2390's; or one of Plays' curves.",
)];

#[derive(Deserialize)]
struct Aspect {
    ratio: Option<String>,
}

#[derive(Deserialize)]
struct Crop {
    crop: Option<String>,
}

#[derive(Deserialize)]
struct Fit {
    fit: String,
}

#[derive(Deserialize)]
struct ToneArgs {
    curve: String,
}

/// The aspect ratio `args` name; none for the file's own.
fn aspect(args: Args) -> Result<Option<Ratio>, Error> {
    let Aspect { ratio } = args.read()?;
    Ok(named(&ASPECT_RATIOS, ratio))
}

/// The crop `args` name; none for no crop.
fn crop(args: Args) -> Result<Option<Ratio>, Error> {
    let Crop { crop } = args.read()?;
    Ok(named(&CROPS, crop))
}

/// Show each at the aspect ratio `args` name.
fn set_aspect_ratio_of_each(args: Args, players: &Players, cx: &mut App) -> Outcome {
    let ratio = aspect(args)?;
    players.each(cx, |player, cx| player.set_aspect_ratio(ratio, cx));
    done()
}

/// Crop each as `args` say.
fn set_crop_of_each(args: Args, players: &Players, cx: &mut App) -> Outcome {
    let crop = crop(args)?;
    players.each(cx, |player, cx| player.set_crop(crop, cx));
    done()
}

/// How `args` say to fit the picture, checked already to be a way.
fn fit(args: Args) -> Result<VideoFit, Error> {
    let Fit { fit } = args.read()?;
    Ok(VideoFit::from_key(&fit).unwrap_or(VideoFit::Contain))
}

/// Fit each's picture as `args` say.
fn set_fit_of_each(args: Args, players: &Players, cx: &mut App) -> Outcome {
    let fit = fit(args)?;
    players.each(cx, |player, cx| player.set_fit(fit, cx));
    done()
}

/// How `args` say to tone map, checked already to be a way.
fn tone(args: Args) -> Result<Tone, Error> {
    let ToneArgs { curve } = args.read()?;
    Ok(Tone::from_key(&curve).unwrap_or_default())
}

/// Tone map each as `args` say.
fn set_tone_of_each(args: Args, players: &Players, cx: &mut App) -> Outcome {
    let tone = tone(args)?;
    players.each(cx, |player, cx| player.set_tone(tone, cx));
    done()
}

fn names(ratios: &[Ratio]) -> Vec<&'static str> {
    ratios.iter().map(|ratio| ratio.name).collect()
}

/// The one of `ratios` called `name`, checked already to be one.
fn named(ratios: &[Ratio], name: Option<String>) -> Option<Ratio> {
    let name = name?;
    ratios.iter().copied().find(|ratio| ratio.name == name)
}

/// Show the block in front at `ratio`, or as the file is.
pub fn set_aspect_ratio(ratio: Option<Ratio>) -> Run {
    Run::with(
        "block.video.set_aspect_ratio",
        json!({"ratio": ratio.map(|ratio| ratio.name)}),
    )
}

/// Crop the block in front to `crop`, or not at all.
pub fn set_crop(crop: Option<Ratio>) -> Run {
    Run::with(
        "block.video.set_crop",
        json!({"crop": crop.map(|crop| crop.name)}),
    )
}

/// Fit the block in front's picture as `fit` says.
pub fn set_fit(fit: VideoFit) -> Run {
    Run::with("block.fit", json!({"fit": fit.key()}))
}

/// Tone map the block in front as `tone` says.
pub fn set_tone_mapping(tone: Tone) -> Run {
    Run::with("block.video.set_tone_mapping", json!({"curve": tone.key()}))
}

#[cfg(test)]
#[path = "tests/video.rs"]
mod tests;
