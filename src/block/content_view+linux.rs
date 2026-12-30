use gpui::{Background, Bounds, ContentTransform, Pixels, Upscaling, Window};

use media::picture::{Frame, Look};
use media::player::Player;

/// The source of the frames of a video. On Linux it holds nothing, because the
/// window draws each frame itself.
#[derive(Clone, Copy)]
pub struct Feed;

/// Returns the source of the frames of `player`.
pub fn feed(_: &Player) -> Feed {
    Feed
}

/// Draws `frame` at `shown`.
///
/// The planes of the frame are converted on the GPU, with the gamma for SDR or
/// HDR of `look`, and scaled up as `upscaling` says. HDR is tone mapped by the
/// curve of the video if `look` allows it: first Dolby Vision's for the shot,
/// and then HDR10+'s for the scene. Otherwise it uses the curve of Plays.
///
/// The background under the picture is already painted, so this function
/// ignores it.
#[allow(clippy::too_many_arguments)]
pub fn paint(
    window: &mut Window,
    shown: Bounds<Pixels>,
    frame: Frame,
    look: Look,
    content: ContentTransform,
    upscaling: Upscaling,
    _under: Option<Background>,
    _feed: &Feed,
) {
    let on = look.tone.own;
    let scene = frame.scene_curve.filter(|_| on);
    let shot = frame.shot_curve.as_deref().filter(|_| on).copied();
    window.paint_yuv_frame(
        shown,
        frame.frame,
        look.gamma_of(frame.hdr),
        scene,
        shot,
        look.tone.curve,
        content,
        upscaling,
    );
}
