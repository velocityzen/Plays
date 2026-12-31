//! Commands and events for the picture of a block (`block.video.` and
//! `block.fit`).
//!
//! They select a video track, take a screenshot, and rotate, flip, crop and
//! fit the picture. They look around in 360° video. They also set the aspect
//! ratio, upscaling, deinterlacing, deblocking, debanding and tone mapping.

use gpui::{App, AppContext as _, Context, Window};
use serde::Deserialize;
use serde_json::json;

use super::{Switch, done, select_track, select_tracks};
use crate::api::args::{Arg, Kind};
use crate::api::events::EventKind;
use crate::api::registry::{Args, Outcome, Spec};
use crate::api::target;
use crate::api::{self, Error, Run};
use crate::block::{Block, Towards};
use crate::player_window::all::Blocks;
use crate::settings::{Debanding, Deblocking, Upscaling, VideoFit};
use media::framing::{ASPECT_RATIOS, CROPS, Ratio};
use media::hdr::ColorFormat;
use media::picture::Tone;
use media::source::address;
use media::sphere::Projection;
use media::tracks::TrackKind;
use media::zoom::{MAX_ZOOM, MIN_ZOOM};

/// The commands for the picture of a block, except those for its fit.
pub const COMMANDS: &[Spec] = &[
    Spec::block(
        "block.video.next_track",
        "Next Video Track",
        "Show the next video track of the file. From the last track, go to the first track.",
        |block, _, cx| block.next_track(TrackKind::Video, cx),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["angle", "stream"])
    .keys(&["v"])
    .in_window(
        "Show the next video track of every file in {window}. From the last track, go to the first \
         track.",
    ),
    Spec::block(
        "block.video.previous_track",
        "Previous Video Track",
        "Show the previous video track of the file. From the first track, go to the last track.",
        |block, _, cx| block.previous_track(TrackKind::Video, cx),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["angle", "stream"])
    .keys(&["shift-v"])
    .in_window(
        "Show the previous video track of every file in {window}. From the first track, go to the \
         last track.",
    ),
    Spec::block_with(
        "block.video.select_track",
        "Pick Video Track",
        "Show one of the video tracks of the file.",
        TRACK,
        |args, block, _, cx| select_track(args, TrackKind::Video, block, cx),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["angle", "stream"])
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| json!(block.picked(TrackKind::Video)))
    })
    .in_window_with(
        "Show a video track in every file in {window} that has that track.",
        |args, blocks, cx| select_tracks(args, TrackKind::Video, blocks, cx),
    ),
    Spec::block(
        "block.video.rotate_right",
        "Rotate Right",
        "Turn the picture a quarter turn clockwise.",
        |block, _, cx| block.rotate(1, cx),
    )
    .keywords(&["turn", "clockwise", "orientation"])
    .keys(&["secondary-r"])
    .in_window(
        "Turn the picture of every file in {window} a quarter turn clockwise.",
    ),
    Spec::block(
        "block.video.rotate_left",
        "Rotate Left",
        "Turn the picture a quarter turn counterclockwise.",
        |block, _, cx| block.rotate(-1, cx),
    )
    .keywords(&["turn", "counterclockwise", "orientation"])
    .keys(&["secondary-l"])
    .in_window(
        "Turn the picture of every file in {window} a quarter turn counterclockwise.",
    ),
    Spec::block(
        "block.video.flip_horizontally",
        "Flip Horizontally",
        "Mirror the picture left to right.",
        |block, _, cx| block.flip_horizontally(cx),
    )
    .keywords(&["mirror"])
    .keys(&["secondary-shift-h"])
    .in_window(
        "Mirror the picture of every file in {window} left to right.",
    ),
    Spec::block(
        "block.video.flip_vertically",
        "Flip Vertically",
        "Turn the picture upside down as a mirror image.",
        |block, _, cx| block.flip_vertically(cx),
    )
    .keywords(&["mirror", "upside down"])
    .keys(&["secondary-shift-v"])
    .in_window(
        "Turn the picture of every file in {window} upside down as a mirror image.",
    ),
    Spec::block(
        "block.video.next_aspect_ratio",
        "Next Aspect Ratio",
        "Show the picture at the next aspect ratio. From the last one, go to the aspect ratio of the file.",
        |block, _, cx| block.next_aspect_ratio(cx),
    )
    .keywords(&["shape", "stretch"])
    .keys(&["x"])
    .in_window(
        "Show the picture of every file in {window} at its next aspect ratio. From the last one, \
         go to the aspect ratio of the file.",
    ),
    Spec::block(
        "block.video.previous_aspect_ratio",
        "Previous Aspect Ratio",
        "Show the picture at the previous aspect ratio. From the first one, go to the aspect ratio of the file.",
        |block, _, cx| block.previous_aspect_ratio(cx),
    )
    .keywords(&["shape", "stretch"])
    .keys(&["shift-x"])
    .in_window(
        "Show the picture of every file in {window} at its previous aspect ratio. From the first \
         one, go to the aspect ratio of the file.",
    ),
    Spec::block_with(
        "block.video.set_aspect_ratio",
        "Aspect Ratio",
        "Show the picture at an aspect ratio, or at the aspect ratio of the file.",
        ASPECT,
        |args, block, _, cx| {
            block.set_aspect_ratio(aspect(args)?, cx);
            done()
        },
    )
    .keywords(&["shape", "stretch"])
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| {
            json!(block.adjustments().aspect.map(|ratio| ratio.name))
        })
    })
    .in_window_with(
        "Show the picture of every file in {window} at an aspect ratio, or at the aspect ratio of \
         the file.",
        set_aspect_ratio_of_each,
    ),
    Spec::block(
        "block.video.next_crop",
        "Next Crop",
        "Crop the picture to the next shape. From the last shape, remove the crop.",
        |block, _, cx| block.next_crop(cx),
    )
    .keywords(&["cut", "black bars", "zoom"])
    .keys(&["c"])
    .in_window(
        "Crop the picture of every file in {window} to its next shape. From the last shape, remove \
         the crop.",
    ),
    Spec::block(
        "block.video.previous_crop",
        "Previous Crop",
        "Crop the picture to the previous shape. From the first shape, remove the crop.",
        |block, _, cx| block.previous_crop(cx),
    )
    .keywords(&["cut", "black bars", "zoom"])
    .keys(&["shift-c"])
    .in_window(
        "Crop the picture of every file in {window} to its previous shape. From the first shape, \
         remove the crop.",
    ),
    Spec::block_with(
        "block.video.set_crop",
        "Crop",
        "Crop the picture to a shape, or remove the crop.",
        CROP,
        |args, block, _, cx| {
            block.set_crop(crop(args)?, cx);
            done()
        },
    )
    .keywords(&["cut", "black bars", "zoom"])
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| {
            json!(block.adjustments().crop.map(|ratio| ratio.name))
        })
    })
    .in_window_with(
        "Crop the picture of every file in {window} to a shape, or remove the crop.",
        set_crop_of_each,
    ),
    Spec::block(
        "block.video.next_projection",
        "Next Projection",
        "Show the picture with the next projection of 360° video. From the last one, go to what the file says, then to a flat picture.",
        |block, _, cx| block.next_projection(cx),
    )
    .keywords(PROJECTION)
    .in_window(
        "Show the picture of every file in {window} with its next projection of 360° video.",
    ),
    Spec::block(
        "block.video.previous_projection",
        "Previous Projection",
        "Show the picture with the previous projection of 360° video. From a flat picture, go to what the file says, then to the last projection.",
        |block, _, cx| block.previous_projection(cx),
    )
    .keywords(PROJECTION)
    .in_window(
        "Show the picture of every file in {window} with its previous projection of 360° video.",
    ),
    Spec::block_with(
        "block.video.set_projection",
        "Projection",
        "Look around in 360° or 180° video whose file does not name its projection, or show the picture flat. Drag the picture to turn the view. Plays keeps the projection with the file. A device that you cast to gets the file as it is, without the view.",
        PROJECT,
        |args, block, _, cx| {
            block.set_projection(projection(args)?, cx);
            done()
        },
    )
    .keywords(PROJECTION)
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| {
            json!(block.adjustments().projection.map(Projection::key))
        })
    })
    .in_window_with(
        "Look around in every file in {window} as 360° or 180° video, or show the pictures flat.",
        set_projection_of_each,
    ),
    Spec::block(
        "block.video.next_color_format",
        "Next Color Format",
        "Read the colors of the video as the next format. From the last one, go to what the file says, then to SDR.",
        |block, _, cx| block.next_color_format(cx),
    )
    .keywords(COLOR_FORMAT)
    .in_window(
        "Read the colors of every video in {window} as the next format.",
    ),
    Spec::block(
        "block.video.previous_color_format",
        "Previous Color Format",
        "Read the colors of the video as the previous format. From SDR, go to what the file says, then to the last format.",
        |block, _, cx| block.previous_color_format(cx),
    )
    .keywords(COLOR_FORMAT)
    .in_window(
        "Read the colors of every video in {window} as the previous format.",
    ),
    Spec::block_with(
        "block.video.set_color_format",
        "Color Format",
        "Say how the colors of the video are coded, if the file does not say it or is wrong. Use it for an HDR video that looks gray, or for an SDR video that looks too bright. The file does not change. Plays keeps the choice for the file.",
        READ_AS,
        |args, block, _, cx| {
            block.set_color_format(color_format(args)?, cx);
            done()
        },
    )
    .keywords(COLOR_FORMAT)
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| {
            json!(block.adjustments().colors.map(ColorFormat::key))
        })
    })
    .in_window_with(
        "Say how the colors of every video in {window} are coded, in place of what the files say.",
        set_color_format_of_each,
    ),
    Spec::block(
        "block.video.reset_picture",
        "Reset Picture",
        "Show the picture as it is in the file: not turned, flipped, reshaped, cropped or zoomed, and with the projection and the colors that the file names. Fit it in the block or fill the block, as Settings say.",
        |block, _, cx| block.reset_picture(cx),
    )
    .keywords(&["undo", "original"])
    .keys(&["secondary-0"])
    .in_window(
        "Show the picture of every file in {window} as it is in the file: not turned, flipped, \
         reshaped, cropped or zoomed, and with the projection and the colors that the file names. Fit it in its \
         block or fill the block, as Settings say.",
    ),
    Spec::block(
        "block.video.zoom_in",
        "Zoom In",
        "Make the picture larger. The block shows the middle part of it.",
        |block, _, cx| block.zoom_in(cx),
    )
    .keywords(ZOOM)
    .keys(&["secondary-=", "secondary-+"])
    .in_window("Make the picture of every file in {window} larger."),
    Spec::block(
        "block.video.zoom_out",
        "Zoom Out",
        "Make a zoomed picture smaller, until it fits the block again.",
        |block, _, cx| block.zoom_out(cx),
    )
    .keywords(ZOOM)
    .keys(&["secondary--"])
    .in_window(
        "Make each zoomed picture in {window} smaller, until it fits its block again.",
    ),
    Spec::block_with(
        "block.video.set_zoom",
        "Zoom",
        "Set how large the picture is. The block shows the part that has room.",
        ZOOM_TO,
        |args, block, _, cx| {
            block.set_zoom(zoom(args)?, cx);
            done()
        },
    )
    .keywords(ZOOM)
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| json!(block.zoom_percent()))
    })
    .in_window_with(
        "Set how large the picture of every file in {window} is.",
        set_zoom_of_each,
    ),
    Spec::block(
        "block.video.reset_zoom",
        "Reset Zoom",
        "Show the picture without a zoom.",
        |block, _, cx| block.reset_zoom(cx),
    )
    .keywords(ZOOM)
    .in_window("Show the picture of every file in {window} without a zoom."),
    Spec::block(
        "block.video.look_left",
        "Look Left",
        "While the picture is zoomed, show more of it towards the left. In 360° video, turn the view that way.",
        |block, _, cx| block.look_towards(Towards::Left, cx),
    )
    .keywords(LOOK)
    .keys(&["secondary-shift-left"])
    .in_window(
        "Show more of each zoomed picture in {window} towards the left, and turn the view of 360° \
         video that way.",
    ),
    Spec::block(
        "block.video.look_right",
        "Look Right",
        "While the picture is zoomed, show more of it towards the right. In 360° video, turn the view that way.",
        |block, _, cx| block.look_towards(Towards::Right, cx),
    )
    .keywords(LOOK)
    .keys(&["secondary-shift-right"])
    .in_window(
        "Show more of each zoomed picture in {window} towards the right, and turn the view of 360° \
         video that way.",
    ),
    Spec::block(
        "block.video.look_up",
        "Look Up",
        "While the picture is zoomed, show more of it towards the top. In 360° video, turn the view that way.",
        |block, _, cx| block.look_towards(Towards::Up, cx),
    )
    .keywords(LOOK)
    .keys(&["secondary-shift-up"])
    .in_window(
        "Show more of each zoomed picture in {window} towards the top, and turn the view of 360° \
         video that way.",
    ),
    Spec::block(
        "block.video.look_down",
        "Look Down",
        "While the picture is zoomed, show more of it towards the bottom. In 360° video, turn the view that way.",
        |block, _, cx| block.look_towards(Towards::Down, cx),
    )
    .keywords(LOOK)
    .keys(&["secondary-shift-down"])
    .in_window(
        "Show more of each zoomed picture in {window} towards the bottom, and turn the view of 360° \
         video that way.",
    ),
    Spec::block(
        "block.video.look_to_front",
        "Look to the Front",
        "Turn the view of 360° video back to the front. While a flat picture is zoomed, show its middle.",
        |block, _, cx| block.look_to_front(cx),
    )
    .keywords(LOOK)
    .in_window(
        "Turn the view of every 360° video in {window} back to the front, and show the middle of \
         each zoomed picture.",
    ),
    Spec::block(
        "block.video.take_screenshot",
        "Take Screenshot",
        "Save the frame that shows now as a file, and tell where the file is.",
        take_screenshot,
    )
    .returns(
        "{path}: the path of the file, which Plays sends once it is saved.",
    )
    .keywords(&["capture", "image", "frame", "snapshot"])
    .keys(&["z"])
    .in_window_by(
        "Save the frame that shows now in every file in {window} as a file, and tell where each \
         file is.",
        |blocks, cx| {
            blocks.each_in_window(cx, |block, window, cx| {
                drop(block.take_screenshot(window, cx));
            });
        },
    ),
    Spec::block(
        "block.video.copy_screenshot",
        "Copy Screenshot",
        "Copy the frame that shows now to the clipboard, without saving a file.",
        |block, window, cx| block.copy_screenshot(window, cx),
    )
    .keywords(&["capture", "image", "frame", "snapshot", "clipboard"])
    .keys(&["ctrl-z"]),
    Spec::block(
        "block.video.next_tone_mapping",
        "Next Tone Mapping",
        "Fit HDR to the screen with the next curve: Auto, then each curve in Plays in turn.",
        |block, _, cx| block.next_tone_mapping(cx),
    )
    .keywords(TONE_MAPPING)
    .keys(&["b"])
    .in_window(
        "Fit the HDR of every file in {window} to the screen with its next curve.",
    ),
    Spec::block(
        "block.video.previous_tone_mapping",
        "Previous Tone Mapping",
        "Fit HDR to the screen with the previous curve: each curve in Plays in reverse order, then Auto.",
        |block, _, cx| block.previous_tone_mapping(cx),
    )
    .keywords(TONE_MAPPING)
    .keys(&["shift-b"])
    .in_window(
        "Fit the HDR of every file in {window} to the screen with its previous curve.",
    ),
    Spec::block_with(
        "block.video.set_tone_mapping",
        "Tone Mapping",
        "Fit HDR to the screen with the curves that the video has, or with one of the curves in Plays.",
        TONE,
        |args, block, _, cx| {
            block.set_tone(tone(args)?, cx);
            done()
        },
    )
    .keywords(TONE_MAPPING)
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| json!(block.tone().key()))
    })
    .in_window_with(
        "Fit the HDR of every file in {window} to the screen. Use the curves that its video has, \
         or one of the curves in Plays.",
        set_tone_of_each,
    ),
    Spec::block(
        "block.video.next_upscaling",
        "Next Upscaling",
        "When the picture shows larger than the video, scale it up the next way: smooth, sharp, then nearest, then smooth again.",
        |block, _, cx| block.next_upscaling(cx),
    )
    .keywords(UPSCALING)
    .in_window(
        "Scale up the picture of every file in {window} the next way.",
    ),
    Spec::block(
        "block.video.previous_upscaling",
        "Previous Upscaling",
        "When the picture shows larger than the video, scale it up the previous way: nearest, sharp, then smooth, then nearest again.",
        |block, _, cx| block.previous_upscaling(cx),
    )
    .keywords(UPSCALING)
    .in_window(
        "Scale up the picture of every file in {window} the previous way.",
    ),
    Spec::block_with(
        "block.video.set_upscaling",
        "Upscaling",
        "When the picture shows larger than the video, scale it up smoothly, or show each video pixel as a block for pixel art.",
        UPSCALE,
        |args, block, _, cx| {
            block.set_upscaling(upscaling(args)?, cx);
            done()
        },
    )
    .keywords(UPSCALING)
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| json!(block.upscaling().key()))
    })
    .in_window_with(
        "When a picture in {window} shows larger than its video, scale it up smoothly, or show \
         each video pixel as a block.",
        set_upscaling_of_each,
    ),
    Spec::block(
        "block.video.deinterlace.toggle",
        "Deinterlace",
        "Show video made for TV as one frame for each field, so that it moves without combed lines. Or show each frame as it is.",
        |block, _, cx| block.turn_deinterlace(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&["block.video.deinterlace.on", "block.video.deinterlace.off"])
    .keywords(DEINTERLACING)
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| json!(block.deinterlaces()))
    })
    .in_window_by(
        "Show the video of every file in {window} as one frame for each field, unless all files \
         show it that way already. If they do, show each frame as it is.",
        |blocks, cx| blocks.turn_deinterlace(|on| Switch::Toggle.turn(on), cx),
    ),
    Spec::block(
        "block.video.deinterlace.on",
        "Start Deinterlacing",
        "Show video made for TV as one frame for each field, unless it shows that way already.",
        |block, _, cx| block.turn_deinterlace(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.video.deinterlace.on"])
    .keywords(DEINTERLACING)
    .in_window_by(
        "Show the video of every file in {window} as one frame for each field.",
        |blocks, cx| blocks.turn_deinterlace(|on| Switch::On.turn(on), cx),
    ),
    Spec::block(
        "block.video.deinterlace.off",
        "Stop Deinterlacing",
        "Show each frame of the video as it is, unless it shows that way already.",
        |block, _, cx| block.turn_deinterlace(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.video.deinterlace.off"])
    .keywords(DEINTERLACING)
    .in_window_by(
        "Show each frame of the video of every file in {window} as it is.",
        |blocks, cx| blocks.turn_deinterlace(|on| Switch::Off.turn(on), cx),
    ),
    Spec::block(
        "block.video.next_deblocking",
        "Next Deblocking",
        "Smooth the edges of the blocks in the video the next way: off, light, then strong, then off again.",
        |block, _, cx| block.next_deblocking(cx),
    )
    .keywords(DEBLOCKING)
    .in_window(
        "Smooth the edges of the blocks in the video of every file in {window} the next way.",
    ),
    Spec::block(
        "block.video.previous_deblocking",
        "Previous Deblocking",
        "Smooth the edges of the blocks in the video the previous way: strong, light, then off, then strong again.",
        |block, _, cx| block.previous_deblocking(cx),
    )
    .keywords(DEBLOCKING)
    .in_window(
        "Smooth the edges of the blocks in the video of every file in {window} the previous way.",
    ),
    Spec::block_with(
        "block.video.set_deblocking",
        "Deblocking",
        "Smooth the edges of the blocks that older video shows at low bitrates: lightly, strongly, or not at all.",
        DEBLOCK,
        |args, block, _, cx| {
            block.set_deblocking(deblocking(args)?, cx);
            done()
        },
    )
    .keywords(DEBLOCKING)
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| json!(block.deblocking().key()))
    })
    .in_window_with(
        "Smooth the edges of the blocks in the video of every file in {window}: lightly, strongly, \
         or not at all.",
        set_deblocking_of_each,
    ),
    Spec::block(
        "block.video.next_debanding",
        "Next Debanding",
        "Smooth the bands in flat areas of the video the next way: off, light, then strong, then off again.",
        |block, _, cx| block.next_debanding(cx),
    )
    .keywords(DEBANDING)
    .in_window("Smooth the bands in the video of every file in {window} the next way."),
    Spec::block(
        "block.video.previous_debanding",
        "Previous Debanding",
        "Smooth the bands in flat areas of the video the previous way: strong, light, then off, then strong again.",
        |block, _, cx| block.previous_debanding(cx),
    )
    .keywords(DEBANDING)
    .in_window("Smooth the bands in the video of every file in {window} the previous way."),
    Spec::block_with(
        "block.video.set_debanding",
        "Debanding",
        "Smooth the bands and patches that show in flat areas of the video, such as a sky: lightly, strongly, or not at all.",
        DEBAND,
        |args, block, _, cx| {
            block.set_debanding(debanding(args)?, cx);
            done()
        },
    )
    .keywords(DEBANDING)
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| json!(block.debanding().key()))
    })
    .in_window_with(
        "Smooth the bands in the video of every file in {window}: lightly, strongly, or not at all.",
        set_debanding_of_each,
    ),
];

/// The events for the picture of a block.
pub const EVENTS: &[EventKind] = &[
    EventKind::block(
        "block.video.deinterlace.on",
        "A block starts to show its video as one frame for each field.",
        &[],
    ),
    EventKind::block(
        "block.video.deinterlace.off",
        "A block starts to show each frame of its video as it is.",
        &[],
    ),
];

const ZOOM: &[&str] = &[
    "magnify", "enlarge", "pinch", "details", "larger", "smaller",
];

const LOOK: &[&str] = &[
    "pan", "move", "scroll", "zoom", "360", "180", "vr", "turn", "around",
];

const PROJECTION: &[&str] = &[
    "360",
    "180",
    "vr",
    "spherical",
    "sphere",
    "panorama",
    "equirectangular",
    "cubemap",
    "fisheye",
    "look around",
];

const COLOR_FORMAT: &[&str] = &[
    "hdr",
    "sdr",
    "hdr10",
    "hlg",
    "pq",
    "p3",
    "bt.2020",
    "colour",
    "color space",
    "label",
    "washed out",
    "gray",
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

const DEBLOCKING: &[&str] = &[
    "blocks",
    "blocky",
    "artifacts",
    "compression",
    "macroblocks",
    "smoothing",
    "filter",
];

const DEBANDING: &[&str] = &[
    "bands",
    "banding",
    "patches",
    "gradient",
    "sky",
    "posterization",
    "artifacts",
    "compression",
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

/// The command `block.fit`. Its id is in the namespace of
/// [`block`](super::block), which lists it.
pub const BLOCK_FIT: Spec = Spec::block_with(
    "block.fit",
    "Fit or Fill",
    "Fit the whole picture in the block, or fill the block with the picture and crop its edges.",
    FIT,
    |args, block, _, cx| {
        block.set_fit(fit(args)?, cx);
        done()
    },
)
.keywords(FILL)
.state(|target, cx| target::read_block(target, cx, |block, _| json!(block.fit().key())))
.in_window_with(
    "Fit the whole picture of every file in {window} in its block, or fill each block with its \
     picture and crop the edges.",
    set_fit_of_each,
);

/// The command `block.fit.toggle`. Its id is in the namespace of
/// [`block`](super::block), which lists it.
pub const BLOCK_FIT_TOGGLE: Spec = Spec::block(
    "block.fit.toggle",
    "Fit/Fill",
    "If the block shows the whole picture, fill the block with it and crop its edges. If not, show the whole picture.",
    |block, _, cx| block.set_fit(block.fit().other(), cx),
)
.keywords(FILL)
.keys(&["ctrl-\\"])
.in_window_by(
    "Fill every block in {window} with its picture and crop the edges, unless all blocks do so \
     already. If they do, show each picture whole.",
    Blocks::toggle_fit,
)
.window_keys(&["ctrl-|"]);

const FILL: &[&str] = &[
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
    "The number of the track, from 1, in the order of the tracks menu.",
)];

/// An aspect ratio to show the picture at.
const ASPECT: &[Arg] = &[Arg::optional(
    "ratio",
    Kind::Choice(|| names(&ASPECT_RATIOS)),
    "The aspect ratio. With none, the picture has the aspect ratio of the file.",
)];

/// A shape to crop the picture to.
const CROP: &[Arg] = &[Arg::optional(
    "crop",
    Kind::Choice(|| names(&CROPS)),
    "The shape. With none, the picture has no crop.",
)];

/// How the picture covers the sphere around the viewer.
const PROJECT: &[Arg] = &[Arg::optional(
    "projection",
    Kind::Choice(|| Projection::ALL.map(Projection::key).to_vec()),
    "`off` shows the picture flat. `360` and `180` are for the most frequent projection (equirectangular) of the whole sphere and of its front half. `cube-map` is for six faces of a cube, and `fisheye` is for one lens of 180°. With none, the picture has the projection that the file names.",
)];

/// How the colors of the video are coded.
const READ_AS: &[Arg] = &[Arg::optional(
    "color_format",
    Kind::Choice(|| ColorFormat::ALL.map(ColorFormat::key).to_vec()),
    "`sdr` ignores an HDR label. `hdr10` is PQ in BT.2020, `hdr-p3` is PQ in P3, as in many film masters, and `hlg` is HLG in BT.2020. With none, the colors are as the file says.",
)];

/// How far to zoom into the picture.
const ZOOM_TO: &[Arg] = &[Arg::required(
    "zoom",
    Kind::Number {
        min: MIN_ZOOM as f64 * 100.,
        max: Some(MAX_ZOOM as f64 * 100.),
    },
    "The size in percent. 100 is the picture as it fits the block, or fills it.",
)];

/// How to fit the picture in the block.
const FIT: &[Arg] = &[Arg::required(
    "fit",
    Kind::Choice(|| VideoFit::ALL.map(VideoFit::key).to_vec()),
    "`fit` shows the whole picture. `fill` fills the block and crops the edges of the picture.",
)];

/// How to scale the picture up.
const UPSCALE: &[Arg] = &[Arg::required(
    "upscaling",
    Kind::Choice(|| Upscaling::ALL.map(Upscaling::key).to_vec()),
    "`smooth` mixes the pixels of the video softly. `sharp` shows blocks whose edges span one screen pixel, so that they look even at any size. `nearest` shows blocks with hard edges.",
)];

/// How to deblock.
const DEBLOCK: &[Arg] = &[Arg::required(
    "deblocking",
    Kind::Choice(|| Deblocking::ALL.map(Deblocking::key).to_vec()),
    "`off` shows the edges of the blocks as they are. `light` moves the samples on each side of an edge a little closer together. `strong` averages three samples on each side, where both sides are flat.",
)];

/// How to deband.
const DEBAND: &[Arg] = &[Arg::required(
    "debanding",
    Kind::Choice(|| Debanding::ALL.map(Debanding::key).to_vec()),
    "`off` shows the bands as they are. `light` smooths the smallest steps, which most bands have. `strong` also smooths steps twice as large, and can smooth faint texture with them.",
)];

/// How to tone map HDR.
const TONE: &[Arg] = &[Arg::required(
    "curve",
    Kind::Choice(|| Tone::all().map(Tone::key).collect()),
    "If the video has curves from Dolby Vision or HDR10+, `auto` uses them. If not, `auto` uses the BT.2390 curve. Or give one of the curves in Plays.",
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
struct ProjectionArgs {
    projection: Option<String>,
}

#[derive(Deserialize)]
struct ColorFormatArgs {
    color_format: Option<String>,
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
struct ZoomArgs {
    zoom: f32,
}

#[derive(Deserialize)]
struct UpscalingArgs {
    upscaling: String,
}

#[derive(Deserialize)]
struct DeblockingArgs {
    deblocking: String,
}

#[derive(Deserialize)]
struct DebandingArgs {
    debanding: String,
}

/// The aspect ratio `args` name; none for the file's own.
/// Save the frame that `block` shows, answering once it is.
fn take_screenshot(block: &mut Block, window: &mut Window, cx: &mut Context<Block>) {
    let taking = block.take_screenshot(window, cx);
    let answer = cx.background_spawn(async move {
        let taken = taking
            .await
            .map_err(|_| Error::failed("Plays quit before it saved the screenshot"))?;
        let path = taken.map_err(Error::failed)?;
        Ok(json!({"path": address(&path)}))
    });
    api::answer_later(answer, cx);
}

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
fn set_aspect_ratio_of_each(args: Args, blocks: &Blocks, cx: &mut App) -> Outcome {
    let ratio = aspect(args)?;
    blocks.each(cx, |block, cx| block.set_aspect_ratio(ratio, cx));
    done()
}

/// Crop each as `args` say.
fn set_crop_of_each(args: Args, blocks: &Blocks, cx: &mut App) -> Outcome {
    let crop = crop(args)?;
    blocks.each(cx, |block, cx| block.set_crop(crop, cx));
    done()
}

/// How far `args` say to zoom, in percent.
fn zoom(args: Args) -> Result<f32, Error> {
    let ZoomArgs { zoom } = args.read()?;
    Ok(zoom)
}

/// Zoom into each as `args` say.
fn set_zoom_of_each(args: Args, blocks: &Blocks, cx: &mut App) -> Outcome {
    let zoom = zoom(args)?;
    blocks.each(cx, |block, cx| block.set_zoom(zoom, cx));
    done()
}

/// The projection `args` name; none for the file's own.
fn projection(args: Args) -> Result<Option<Projection>, Error> {
    let ProjectionArgs { projection } = args.read()?;
    Ok(projection.and_then(|key| Projection::from_key(&key)))
}

/// Show each with the projection `args` name.
fn set_projection_of_each(args: Args, blocks: &Blocks, cx: &mut App) -> Outcome {
    let projection = projection(args)?;
    blocks.each(cx, |block, cx| block.set_projection(projection, cx));
    done()
}

/// The color format `args` name; none for the file's label.
fn color_format(args: Args) -> Result<Option<ColorFormat>, Error> {
    let ColorFormatArgs { color_format } = args.read()?;
    Ok(color_format.and_then(|key| ColorFormat::from_key(&key)))
}

/// Read each as the color format `args` name.
fn set_color_format_of_each(args: Args, blocks: &Blocks, cx: &mut App) -> Outcome {
    let colors = color_format(args)?;
    blocks.each(cx, |block, cx| block.set_color_format(colors, cx));
    done()
}

/// How `args` say to fit the picture, checked already to be a way.
fn fit(args: Args) -> Result<VideoFit, Error> {
    let Fit { fit } = args.read()?;
    Ok(VideoFit::from_key(&fit).unwrap_or(VideoFit::Fit))
}

/// Fit each's picture as `args` say.
fn set_fit_of_each(args: Args, blocks: &Blocks, cx: &mut App) -> Outcome {
    let fit = fit(args)?;
    blocks.each(cx, |block, cx| block.set_fit(fit, cx));
    done()
}

/// How `args` say to scale up, checked already to be a way.
fn upscaling(args: Args) -> Result<Upscaling, Error> {
    let UpscalingArgs { upscaling } = args.read()?;
    Ok(Upscaling::from_key(&upscaling).unwrap_or(Upscaling::Smooth))
}

/// Scale each up as `args` say.
fn set_upscaling_of_each(args: Args, blocks: &Blocks, cx: &mut App) -> Outcome {
    let upscaling = upscaling(args)?;
    blocks.each(cx, |block, cx| block.set_upscaling(upscaling, cx));
    done()
}

/// How `args` say to deblock, checked already to be a way.
fn deblocking(args: Args) -> Result<Deblocking, Error> {
    let DeblockingArgs { deblocking } = args.read()?;
    Ok(Deblocking::from_key(&deblocking).unwrap_or(Deblocking::Off))
}

/// Deblock each as `args` say.
fn set_deblocking_of_each(args: Args, blocks: &Blocks, cx: &mut App) -> Outcome {
    let deblocking = deblocking(args)?;
    blocks.each(cx, |block, cx| block.set_deblocking(deblocking, cx));
    done()
}

/// How `args` say to deband, checked already to be a way.
fn debanding(args: Args) -> Result<Debanding, Error> {
    let DebandingArgs { debanding } = args.read()?;
    Ok(Debanding::from_key(&debanding).unwrap_or(Debanding::Off))
}

/// Deband each as `args` say.
fn set_debanding_of_each(args: Args, blocks: &Blocks, cx: &mut App) -> Outcome {
    let debanding = debanding(args)?;
    blocks.each(cx, |block, cx| block.set_debanding(debanding, cx));
    done()
}

/// How `args` say to tone map, checked already to be a way.
fn tone(args: Args) -> Result<Tone, Error> {
    let ToneArgs { curve } = args.read()?;
    Ok(Tone::from_key(&curve).unwrap_or_default())
}

/// Tone map each as `args` say.
fn set_tone_of_each(args: Args, blocks: &Blocks, cx: &mut App) -> Outcome {
    let tone = tone(args)?;
    blocks.each(cx, |block, cx| block.set_tone(tone, cx));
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

/// Returns the action that sets the aspect ratio of the active block. `None`
/// restores the ratio of the file.
pub fn set_aspect_ratio(ratio: Option<Ratio>) -> Run {
    Run::with(
        "block.video.set_aspect_ratio",
        json!({"ratio": ratio.map(|ratio| ratio.name)}),
    )
}

/// Returns the action that crops the picture of the active block to a ratio.
/// `None` removes the crop.
pub fn set_crop(crop: Option<Ratio>) -> Run {
    Run::with(
        "block.video.set_crop",
        json!({"crop": crop.map(|crop| crop.name)}),
    )
}

/// Returns the action that sets the projection of 360° video in the active
/// block. `None` is the projection that the file names.
pub fn set_projection(projection: Option<Projection>) -> Run {
    Run::with(
        "block.video.set_projection",
        json!({"projection": projection.map(Projection::key)}),
    )
}

/// Returns the action that sets the color format that the video of the active
/// block is read as. `None` is what the file says.
pub fn set_color_format(colors: Option<ColorFormat>) -> Run {
    Run::with(
        "block.video.set_color_format",
        json!({"color_format": colors.map(ColorFormat::key)}),
    )
}

/// Returns the action that sets whether the picture of the active block fits
/// in the block or fills it.
pub fn set_fit(fit: VideoFit) -> Run {
    Run::with("block.fit", json!({"fit": fit.key()}))
}

/// Returns the action that sets the upscaling of the active block, which
/// enlarges a small picture.
pub fn set_upscaling(upscaling: Upscaling) -> Run {
    Run::with(
        "block.video.set_upscaling",
        json!({"upscaling": upscaling.key()}),
    )
}

/// Returns the action that sets the deblocking of the active block, which
/// smooths the square edges that strong compression leaves.
pub fn set_deblocking(deblocking: Deblocking) -> Run {
    Run::with(
        "block.video.set_deblocking",
        json!({"deblocking": deblocking.key()}),
    )
}

/// Returns the action that sets the debanding of the active block, which
/// smooths the bands that compression leaves in flat areas.
pub fn set_debanding(debanding: Debanding) -> Run {
    Run::with(
        "block.video.set_debanding",
        json!({"debanding": debanding.key()}),
    )
}

/// Returns the action that sets the tone mapping of the active block, which
/// shows HDR video on a screen with less range.
pub fn set_tone_mapping(tone: Tone) -> Run {
    Run::with("block.video.set_tone_mapping", json!({"curve": tone.key()}))
}

#[cfg(test)]
#[path = "tests/video.rs"]
mod tests;
