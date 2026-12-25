//! How a block shows its video: turned and mirrored as the file says and
//! then as the viewer asks, at another aspect ratio if asked, and cropped to
//! another shape. All of it happens as the picture is drawn (gpui samples
//! its texture turned and cropped), so a change shows at once, paused or
//! not, and costs nothing per frame.

use ::hdr::ActiveArea;
use gpui::{Bounds, ContentTransform, Pixels, px, size};
use subtitles::YCbCr;

use crate::Orientation;

// Picture in Picture's, and the tests'.
#[cfg(any(target_os = "macos", test, feature = "testing"))]
#[path = "framing+macos.rs"]
mod macos;

/// A shape, width over height, as the menus name it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ratio {
    pub name: &'static str,
    pub value: f32,
}

const fn ratio(name: &'static str, value: f32) -> Ratio {
    Ratio { name, value }
}

/// The aspect ratios a picture can be shown at instead of its own.
pub const ASPECT_RATIOS: [Ratio; 6] = [
    ratio("1:1", 1.0),
    ratio("4:3", 4.0 / 3.0),
    ratio("16:10", 16.0 / 10.0),
    ratio("16:9", 16.0 / 9.0),
    ratio("1.85:1", 1.85),
    ratio("2.35:1", 2.35),
];

/// The crop to the part of the frame the shot's picture fills, as Dolby
/// Vision's level 5 gives it, its bars cut: no shape of its own.
pub const BARS_CUT: Ratio = ratio("Bars cut", 0.0);

/// The shapes a picture can be cropped to.
pub const CROPS: [Ratio; 6] = [
    BARS_CUT,
    ratio("1:1", 1.0),
    ratio("4:3", 4.0 / 3.0),
    ratio("16:9", 16.0 / 9.0),
    ratio("1.85:1", 1.85),
    ratio("2.39:1", 2.39),
];

/// The one after `current` in `ratios` (`back`, the one before it), going
/// round through none (as the file is) between the last and the first.
pub fn step_ratio(current: Option<Ratio>, ratios: &[Ratio], back: bool) -> Option<Ratio> {
    let count = ratios.len() + 1;
    let at = ratio_place(current, ratios);
    let at = (if back { at + count - 1 } else { at + 1 }) % count;
    at.checked_sub(1).map(|at| ratios[at])
}

/// Where `current` is among none and then `ratios`: 0 for none, or for one
/// not among them.
pub fn ratio_place(current: Option<Ratio>, ratios: &[Ratio]) -> usize {
    current
        .and_then(|current| ratios.iter().position(|ratio| *ratio == current))
        .map_or(0, |at| at + 1)
}

/// What the viewer changed about a block's picture.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Adjustments {
    /// Turned and mirrored, after the file's own orientation.
    pub orientation: Orientation,
    /// The width over height to show the picture at, as decoded (before
    /// it's turned), instead of its own.
    pub aspect: Option<Ratio>,
    /// The shape to crop the picture to as it shows (turned), centered;
    /// or, `BARS_CUT`, the shot's picture without its bars.
    pub crop: Option<Ratio>,
}

/// How a picture of some size shows, with its adjustments.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Framing {
    /// Width and height shown, in the video's display pixels.
    pub size: (f32, f32),
    /// The file's orientation, then the viewer's.
    orientation: Orientation,
    /// The part of the turned picture kept, across and down (centered).
    kept: (f32, f32),
    /// The video's display size, as decoded.
    video: (f32, f32),
    /// How its pictures are encoded as Y'CbCr, if they are.
    ycbcr: Option<YCbCr>,
    /// Whether it cuts the bars of the shot's picture (`BARS_CUT`).
    cuts_bars: bool,
}

impl Framing {
    /// For a video of display size `video` (as decoded, after its pixel
    /// aspect ratio) that the file says to turn to `stream`. `None` without
    /// a size.
    pub fn new(video: (u32, u32), stream: Orientation, adjustments: &Adjustments) -> Option<Self> {
        let (width, height) = (video.0 as f32, video.1 as f32);
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let width = adjustments
            .aspect
            .map_or(width, |aspect| height * aspect.value);
        let orientation = adjustments.orientation.after(stream);
        let (width, height) = if orientation.sideways() {
            (height, width)
        } else {
            (width, height)
        };
        let kept = match adjustments.crop {
            // As it is, till `with_bars` gives the shot's bars.
            Some(BARS_CUT) => (1.0, 1.0),
            Some(crop) if width / height > crop.value => (height * crop.value / width, 1.0),
            Some(crop) => (1.0, width / crop.value / height),
            None => (1.0, 1.0),
        };
        Some(Self {
            size: (width * kept.0, height * kept.1),
            orientation,
            kept,
            video: (video.0 as f32, video.1 as f32),
            ycbcr: None,
            cuts_bars: adjustments.crop == Some(BARS_CUT),
        })
    }

    /// The same, where it cuts the bars of the shot's picture
    /// (`BARS_CUT`), keeping the part of the frame `active` says the
    /// picture fills, centered. As it is otherwise, or without bars.
    #[must_use]
    pub fn with_bars(self, active: Option<ActiveArea>) -> Self {
        let Some(active) = active.filter(|_| self.cuts_bars) else {
            return self;
        };
        let [left, top, right, bottom] = active.edges();
        let (across, down) = (right - left, bottom - top);
        let kept = if self.orientation.sideways() {
            (down, across)
        } else {
            (across, down)
        };
        Self {
            size: (self.size.0 * kept.0, self.size.1 * kept.1),
            kept,
            ..self
        }
    }

    /// The same, its pictures encoded as `ycbcr` says.
    #[must_use]
    pub fn with_ycbcr(self, ycbcr: Option<YCbCr>) -> Self {
        Self { ycbcr, ..self }
    }

    /// Where the picture goes in `bounds`: fitted in them, or covering them.
    pub fn fit(&self, bounds: Bounds<Pixels>, cover: bool) -> Bounds<Pixels> {
        fit(bounds, self.size, cover)
    }

    /// How the decoded picture is turned: the file's way, then the viewer's.
    pub fn orientation(&self) -> Orientation {
        self.orientation
    }

    /// How wide and tall the decoded picture is when what's kept of it
    /// shows at `shown`: before it's turned, and with what's cropped away.
    pub fn decoded(&self, shown: Bounds<Pixels>) -> (f32, f32) {
        let (width, height) = (
            f32::from(shown.size.width) / self.kept.0,
            f32::from(shown.size.height) / self.kept.1,
        );
        if self.orientation.sideways() {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// How to sample the decoded picture to draw it in its place.
    pub fn content(&self) -> ContentTransform {
        sampling(self.orientation, self.kept)
    }

    /// Where a part of the decoded picture (`[x, y, width, height]`, in
    /// fractions of it, as bitmap subtitles are placed) shows, in fractions
    /// of the shown picture (past 0 to 1 where cropped away), and how to
    /// sample a picture of just that part to draw it there.
    pub fn place(&self, rect: [f32; 4]) -> ([f32; 4], ContentTransform) {
        let [x, y, width, height] = rect;
        let m = self.orientation.matrix();
        let (fx, fy) = self.kept;
        // Turned about the picture's center, then into the part kept.
        let shown = |(sx, sy): (f32, f32)| {
            let (cx, cy) = (sx - 0.5, sy - 0.5);
            let (tx, ty) = (m[0][0] * cx + m[0][1] * cy, m[1][0] * cx + m[1][1] * cy);
            (tx / fx + 0.5, ty / fy + 0.5)
        };
        let (ax, ay) = shown((x, y));
        let (bx, by) = shown((x + width, y + height));
        let (left, top) = (ax.min(bx), ay.min(by));
        let placed = [left, top, ax.max(bx) - left, ay.max(by) - top];
        (placed, sampling(self.orientation, (1.0, 1.0)))
    }
}

/// Subtitles go on the picture as it shows.
impl subtitles::render::Framing for Framing {
    fn fit(&self, bounds: Bounds<Pixels>, cover: bool) -> Bounds<Pixels> {
        Framing::fit(self, bounds, cover)
    }

    fn decoded(&self, shown: Bounds<Pixels>) -> (f32, f32) {
        Framing::decoded(self, shown)
    }

    fn place(&self, rect: [f32; 4]) -> ([f32; 4], ContentTransform) {
        Framing::place(self, rect)
    }

    fn pixels(&self) -> Option<(f32, f32)> {
        Some(self.video)
    }

    fn ycbcr(&self) -> Option<YCbCr> {
        self.ycbcr
    }
}

/// Sampling for a picture turned to `orientation`, of which the part
/// `kept` (across and down, centered) shows. A point of the shown picture,
/// in fractions of it, is one of the turned picture, which turns back into
/// the decoded one by the transpose of the orientation's matrix.
fn sampling(orientation: Orientation, (fx, fy): (f32, f32)) -> ContentTransform {
    let m = orientation.matrix();
    let (cx, cy) = (-fx / 2.0, -fy / 2.0);
    ContentTransform {
        origin: [
            0.5 + m[0][0] * cx + m[1][0] * cy,
            0.5 + m[0][1] * cx + m[1][1] * cy,
        ],
        across: [fx * m[0][0], fx * m[0][1]],
        down: [fy * m[1][0], fy * m[1][1]],
    }
}

/// A picture of `picture` size fitted in `bounds` (letterboxed) or
/// covering them (overflowing), centered. Where that leaves less than a
/// pixel over, as in a window sized for it, which is sized in whole ones,
/// it fills them.
pub fn fit(bounds: Bounds<Pixels>, (width, height): (f32, f32), cover: bool) -> Bounds<Pixels> {
    if width <= 0.0 || height <= 0.0 {
        return bounds;
    }
    let (across, down) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let over = (across - down * width / height).abs();
    if over.min((down - across * height / width).abs()) < 1.0 {
        return bounds;
    }
    let (scale_x, scale_y) = (across / width, down / height);
    let scale = if cover {
        scale_x.max(scale_y)
    } else {
        scale_x.min(scale_y)
    };
    Bounds::centered_at(bounds.center(), size(px(width * scale), px(height * scale)))
}

#[cfg(test)]
#[path = "tests/framing.rs"]
mod tests;
