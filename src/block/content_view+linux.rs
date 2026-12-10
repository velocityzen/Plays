use gpui::{Bounds, ContentTransform, Pixels, Upscaling, Window};

use crate::media::hdr::{ToneMapping, gpui_curve, gpui_shot_curve, gpui_tone_curve};
use crate::media::picture::{Frame, gamma};

/// `frame` drawn at `shown`, its planes converted on the GPU with the gamma
/// for SDR or HDR, tone mapped as `tone` says: by Dolby Vision's curve for
/// its shot, else HDR10+'s for its scene, while it follows them, else by
/// Plays' curve; scaled up as `upscaling` says.
pub fn paint(
    window: &mut Window,
    shown: Bounds<Pixels>,
    frame: Frame,
    tone: ToneMapping,
    content: ContentTransform,
    upscaling: Upscaling,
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
