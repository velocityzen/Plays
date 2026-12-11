use gpui::{Background, Bounds, ContentTransform, Pixels, Upscaling, Window};

use crate::media::hdr::{ToneMapping, gpui_curve, gpui_shot_curve, gpui_tone_curve};
use crate::media::picture::{Frame, gamma};
use crate::media::player::Player;

/// Its frames are drawn as the window draws.
#[derive(Clone, Copy)]
pub struct Feed;

/// Its frames are drawn as the window draws.
pub fn feed(_: &Player) -> Feed {
    Feed
}

/// `frame` drawn at `shown`, its planes converted on the GPU with the gamma
/// for SDR or HDR, tone mapped as `tone` says: by Dolby Vision's curve for
/// its shot, else HDR10+'s for its scene, while it follows them, else by
/// Plays' curve; scaled up as `upscaling` says. What it's drawn over is
/// painted under it already.
#[allow(clippy::too_many_arguments)]
pub fn paint(
    window: &mut Window,
    shown: Bounds<Pixels>,
    frame: Frame,
    tone: ToneMapping,
    content: ContentTransform,
    upscaling: Upscaling,
    _under: Option<Background>,
    _feed: &Feed,
) {
    let on = tone.own;
    let scene = frame.scene_curve.filter(|_| on).map(|c| gpui_curve(&c));
    let shot = frame.shot_curve.filter(|_| on).map(|c| gpui_shot_curve(&c));
    let curve = gpui_tone_curve(tone.curve);
    window.paint_yuv_frame(
        shown,
        frame.frame,
        gamma(frame.hdr),
        scene,
        shot,
        curve,
        content,
        upscaling,
    );
}
