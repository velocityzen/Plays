//! Plays: video frames' planes painted in a window on Linux, which the
//! renderer converts to RGB as it draws them (see PLAYS.md).

use crate::{Bounds, Content, Pixels, Upscaling, Window};

impl Window {
    /// Paint a video frame's planes, converted to RGB with `gamma`
    /// as they are drawn (see PLAYS.md), HDR tone mapped by Dolby Vision's
    /// `shot_curve` if given, else by HDR10+'s `scene_curve` if given, else
    /// by Plays' `tone_curve`, showing the part of it `content` picks,
    /// turned or mirrored as it says, in `bounds`, scaled up as `upscaling`
    /// says where they're bigger than it.
    #[allow(clippy::too_many_arguments)]
    pub fn paint_yuv_frame(
        &mut self,
        bounds: Bounds<Pixels>,
        frame: crate::YuvFrame,
        gamma: f32,
        scene_curve: Option<hdr::SceneCurve>,
        shot_curve: Option<hdr::ShotCurve>,
        tone_curve: hdr::ToneCurve,
        content: impl Into<Content>,
        upscaling: Upscaling,
    ) {
        use crate::PaintSurface;

        self.invalidator.debug_assert_paint();

        let scale_factor = self.scale_factor();
        let bounds = bounds.scale(scale_factor);
        let content_mask = self.content_mask().scale(scale_factor);
        self.next_frame.scene.insert_primitive(PaintSurface {
            order: 0,
            bounds,
            content_mask,
            frame,
            gamma,
            scene_curve,
            shot_curve,
            tone_curve,
            content: content.into(),
            upscaling,
        });
    }
}

#[cfg(test)]
#[path = "tests/yuv_frame.rs"]
mod tests;
