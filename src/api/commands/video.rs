//! `video`: a block's picture: its track, how it's turned, shaped,
//! cropped and fitted in the block, scaled up, deinterlaced, deblocked and
//! tone mapped, and a screenshot of it; and every block's in a window, or
//! in every window.

use gpui::App;
use serde::Deserialize;
use serde_json::json;

use super::{Switch, done, select_track, select_tracks};
use crate::api::args::{Arg, Kind};
use crate::api::events::EventKind;
use crate::api::registry::{Args, Outcome, Spec};
use crate::api::target;
use crate::api::{Error, Run};
use crate::block::Block;
use crate::media::framing::{ASPECT_RATIOS, CROPS, Ratio};
use crate::media::picture::Tone;
use crate::media::tracks::TrackKind;
use crate::player_window::all::Players;
use crate::settings::{Deblocking, Upscaling, VideoFit};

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
    .keywords(&["angle", "stream"])
    .state(|target, cx| {
        target::read_block(target, cx, |player, _| json!(player.picked(TrackKind::Video)))
    }),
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
        "Fit HDR to the screen by the next curve: Auto, then each of Plays' in turn.",
        |player, _, cx| player.next_tone_mapping(cx),
    )
    .keywords(TONE_MAPPING)
    .keys(&["b"]),
    Spec::block(
        "block.video.previous_tone_mapping",
        "Previous Tone Mapping",
        "Fit HDR to the screen by the curve before: Plays' in turn back to Auto.",
        |player, _, cx| player.previous_tone_mapping(cx),
    )
    .keywords(TONE_MAPPING)
    .keys(&["shift-b"]),
    Spec::block_with(
        "block.video.set_tone_mapping",
        "Tone Mapping",
        "Fit HDR to the screen by Auto, the file's dynamic curves, where it has them, or by one of Plays'.",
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
    Spec::block(
        "block.video.next_upscaling",
        "Next Upscaling",
        "Scale the picture up the next way where it's drawn bigger than the video: smooth, sharp, then nearest, smooth again after.",
        |player, _, cx| player.next_upscaling(cx),
    )
    .keywords(UPSCALING),
    Spec::block(
        "block.video.previous_upscaling",
        "Previous Upscaling",
        "Scale the picture up the way before where it's drawn bigger than the video: nearest, sharp, then smooth, nearest again after.",
        |player, _, cx| player.previous_upscaling(cx),
    )
    .keywords(UPSCALING),
    Spec::block_with(
        "block.video.set_upscaling",
        "Upscaling",
        "Scale the picture up where it's drawn bigger than the video: smoothly, or each of its pixels a block, as pixel art wants.",
        UPSCALE,
        |args, player, _, cx| {
            player.set_upscaling(upscaling(args)?, cx);
            done()
        },
    )
    .keywords(UPSCALING)
    .state(|target, cx| {
        target::read_block(target, cx, |player, _| json!(player.upscaling().key()))
    }),
    Spec::block(
        "block.video.deinterlace.toggle",
        "Deinterlace",
        "Show video made for TV a frame each field, as it moves, without combed lines; or each frame as it is.",
        |player, _, cx| player.turn_deinterlace(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&["block.video.deinterlace.on", "block.video.deinterlace.off"])
    .keywords(DEINTERLACING)
    .state(|target, cx| {
        target::read_block(target, cx, |player, _| json!(player.deinterlaces()))
    }),
    Spec::block(
        "block.video.deinterlace.on",
        "Start Deinterlacing",
        "Show video made for TV a frame each field, unless it shows so already.",
        |player, _, cx| player.turn_deinterlace(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.video.deinterlace.on"])
    .keywords(DEINTERLACING),
    Spec::block(
        "block.video.deinterlace.off",
        "Stop Deinterlacing",
        "Show each frame of the video as it is, unless it shows so already.",
        |player, _, cx| player.turn_deinterlace(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.video.deinterlace.off"])
    .keywords(DEINTERLACING),
    Spec::block(
        "block.video.next_deblocking",
        "Next Deblocking",
        "Smooth the edges of the video's blocks the next way: off, light, then strong, off again after.",
        |player, _, cx| player.next_deblocking(cx),
    )
    .keywords(DEBLOCKING),
    Spec::block(
        "block.video.previous_deblocking",
        "Previous Deblocking",
        "Smooth the edges of the video's blocks the way before: strong, light, then off, strong again after.",
        |player, _, cx| player.previous_deblocking(cx),
    )
    .keywords(DEBLOCKING),
    Spec::block_with(
        "block.video.set_deblocking",
        "Deblocking",
        "Smooth the edges of the blocks older video shows at low bitrates, lightly or strongly, or not at all.",
        DEBLOCK,
        |args, player, _, cx| {
            player.set_deblocking(deblocking(args)?, cx);
            done()
        },
    )
    .keywords(DEBLOCKING)
    .state(|target, cx| {
        target::read_block(target, cx, |player, _| json!(player.deblocking().key()))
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
        "Fit the HDR of every file in the window to the screen by Auto, its dynamic curves, where it has them, or by one of Plays'.",
        TONE,
        set_tone_of_each,
    )
    .keywords(EVERY_TONE_MAPPING),
    Spec::blocks(
        "window.video.next_upscaling",
        "Next Upscaling in Window",
        "Scale the picture of every file in the window up its next way.",
        |players, cx| players.each(cx, Block::next_upscaling),
    )
    .keywords(EVERY_UPSCALING),
    Spec::blocks(
        "window.video.previous_upscaling",
        "Previous Upscaling in Window",
        "Scale the picture of every file in the window up its way before.",
        |players, cx| players.each(cx, Block::previous_upscaling),
    )
    .keywords(EVERY_UPSCALING),
    Spec::blocks_with(
        "window.video.set_upscaling",
        "Upscaling in Window",
        "Scale the picture of every file in the window up where it's drawn bigger than the video: smoothly, or each of its pixels a block.",
        UPSCALE,
        set_upscaling_of_each,
    )
    .keywords(EVERY_UPSCALING),
    Spec::blocks(
        "window.video.deinterlace.toggle",
        "Deinterlace in Window",
        "Show the video of every file in the window a frame each field, unless all do already; else each frame as it is.",
        |players, cx| players.turn_deinterlace(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&["block.video.deinterlace.on", "block.video.deinterlace.off"])
    .keywords(EVERY_DEINTERLACING),
    Spec::blocks(
        "window.video.deinterlace.on",
        "Start Deinterlacing in Window",
        "Show the video of every file in the window a frame each field.",
        |players, cx| players.turn_deinterlace(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.video.deinterlace.on"])
    .keywords(EVERY_DEINTERLACING),
    Spec::blocks(
        "window.video.deinterlace.off",
        "Stop Deinterlacing in Window",
        "Show each frame of the video of every file in the window as it is.",
        |players, cx| players.turn_deinterlace(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.video.deinterlace.off"])
    .keywords(EVERY_DEINTERLACING),
    Spec::blocks(
        "window.video.next_deblocking",
        "Next Deblocking in Window",
        "Smooth the edges of the blocks of every file's video in the window its next way.",
        |players, cx| players.each(cx, Block::next_deblocking),
    )
    .keywords(EVERY_DEBLOCKING),
    Spec::blocks(
        "window.video.previous_deblocking",
        "Previous Deblocking in Window",
        "Smooth the edges of the blocks of every file's video in the window its way before.",
        |players, cx| players.each(cx, Block::previous_deblocking),
    )
    .keywords(EVERY_DEBLOCKING),
    Spec::blocks_with(
        "window.video.set_deblocking",
        "Deblocking in Window",
        "Smooth the edges of the blocks of every file's video in the window, lightly or strongly, or not at all.",
        DEBLOCK,
        set_deblocking_of_each,
    )
    .keywords(EVERY_DEBLOCKING),
];

/// How blocks show their video: their events about it.
pub const EVENTS: &[EventKind] = &[
    EventKind::block(
        "block.video.deinterlace.on",
        "A block is set to show its video a frame each field.",
        &[],
    ),
    EventKind::block(
        "block.video.deinterlace.off",
        "A block is set to show each frame of its video as it is.",
        &[],
    ),
];

const DEINTERLACING: &[&str] = &[
    "interlaced",
    "interlacing",
    "fields",
    "combing",
    "tv",
    "broadcast",
    "dvd",
    "yadif",
    "filter",
];

const EVERY_DEINTERLACING: &[&str] = &[
    "every",
    "all",
    "interlaced",
    "interlacing",
    "fields",
    "combing",
    "tv",
    "broadcast",
    "dvd",
    "yadif",
    "filter",
];

const DEBLOCKING: &[&str] = &[
    "blocks",
    "blocky",
    "artifacts",
    "compression",
    "macroblocks",
    "smoothing",
    "filter",
];

const EVERY_DEBLOCKING: &[&str] = &[
    "every",
    "all",
    "blocks",
    "blocky",
    "artifacts",
    "compression",
    "macroblocks",
    "smoothing",
    "filter",
];

const UPSCALING: &[&str] = &[
    "scaling",
    "pixel art",
    "pixelated",
    "nearest neighbor",
    "sharp",
    "smooth",
    "blocky",
    "interpolation",
    "filter",
];

const EVERY_UPSCALING: &[&str] = &[
    "every",
    "all",
    "scaling",
    "pixel art",
    "pixelated",
    "nearest neighbor",
    "sharp",
    "smooth",
    "blocky",
    "interpolation",
    "filter",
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

/// How to scale the picture up.
const UPSCALE: &[Arg] = &[Arg::required(
    "upscaling",
    Kind::Choice(|| Upscaling::ALL.map(Upscaling::key).to_vec()),
    "`smooth` to mix the video's pixels softly, `sharp` for blocks edged over a screen pixel, so they look even at any size, `nearest` for hard-edged blocks.",
)];

/// How to deblock.
const DEBLOCK: &[Arg] = &[Arg::required(
    "deblocking",
    Kind::Choice(|| Deblocking::ALL.map(Deblocking::key).to_vec()),
    "`off` to show the blocks' edges as they are, `light` to nudge the samples either side together, `strong` to average three either side where both are flat.",
)];

/// How to tone map HDR.
const TONE: &[Arg] = &[Arg::required(
    "curve",
    Kind::Choice(|| Tone::all().map(Tone::key).collect()),
    "`auto` for the file's dynamic curves, where it has them, else BT.2390's; or one of Plays' curves. `video` is the old name of `auto`.",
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

#[derive(Deserialize)]
struct UpscalingArgs {
    upscaling: String,
}

#[derive(Deserialize)]
struct DeblockingArgs {
    deblocking: String,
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
    Ok(VideoFit::from_key(&fit).unwrap_or(VideoFit::Fit))
}

/// Fit each's picture as `args` say.
fn set_fit_of_each(args: Args, players: &Players, cx: &mut App) -> Outcome {
    let fit = fit(args)?;
    players.each(cx, |player, cx| player.set_fit(fit, cx));
    done()
}

/// How `args` say to scale up, checked already to be a way.
fn upscaling(args: Args) -> Result<Upscaling, Error> {
    let UpscalingArgs { upscaling } = args.read()?;
    Ok(Upscaling::from_key(&upscaling).unwrap_or(Upscaling::Smooth))
}

/// Scale each up as `args` say.
fn set_upscaling_of_each(args: Args, players: &Players, cx: &mut App) -> Outcome {
    let upscaling = upscaling(args)?;
    players.each(cx, |player, cx| player.set_upscaling(upscaling, cx));
    done()
}

/// How `args` say to deblock, checked already to be a way.
fn deblocking(args: Args) -> Result<Deblocking, Error> {
    let DeblockingArgs { deblocking } = args.read()?;
    Ok(Deblocking::from_key(&deblocking).unwrap_or(Deblocking::Off))
}

/// Deblock each as `args` say.
fn set_deblocking_of_each(args: Args, players: &Players, cx: &mut App) -> Outcome {
    let deblocking = deblocking(args)?;
    players.each(cx, |player, cx| player.set_deblocking(deblocking, cx));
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

/// Scale the block in front's picture up as `upscaling` says.
pub fn set_upscaling(upscaling: Upscaling) -> Run {
    Run::with(
        "block.video.set_upscaling",
        json!({"upscaling": upscaling.key()}),
    )
}

/// Deblock the block in front's video as `deblocking` says.
pub fn set_deblocking(deblocking: Deblocking) -> Run {
    Run::with(
        "block.video.set_deblocking",
        json!({"deblocking": deblocking.key()}),
    )
}

/// Tone map the block in front as `tone` says.
pub fn set_tone_mapping(tone: Tone) -> Run {
    Run::with("block.video.set_tone_mapping", json!({"curve": tone.key()}))
}

#[cfg(test)]
#[path = "tests/video.rs"]
mod tests;
