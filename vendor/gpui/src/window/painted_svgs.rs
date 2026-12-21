//! Plays: each SVG a window draws, by its path, where and in what color,
//! for tests to read: one its assets don't have too, which draws nothing.

use crate::{Bounds, Hsla, Pixels, SharedString, Window};

/// Each SVG a frame drew, by its path, where and in what color, in the
/// order it drew them.
#[derive(Default)]
pub(crate) struct PaintedSvgs(Vec<(SharedString, Bounds<Pixels>, Hsla)>);

impl PaintedSvgs {
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
}

impl Window {
    /// Say the SVG at `path` was painted in `bounds`, in `color`, drawn or
    /// not.
    pub(crate) fn note_painted_svg(
        &mut self,
        path: &SharedString,
        bounds: Bounds<Pixels>,
        color: Hsla,
    ) {
        let painted = (path.clone(), bounds, color);
        self.next_frame.painted_svgs.0.push(painted);
    }

    /// Each SVG the window drew last, by its path, where and in what
    /// color, for tests: one its assets don't have too, which draws
    /// nothing.
    pub fn painted_svgs(&self) -> Vec<(SharedString, Bounds<Pixels>, Hsla)> {
        self.rendered_frame.painted_svgs.0.clone()
    }
}
