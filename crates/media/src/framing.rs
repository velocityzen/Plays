//! How a block shows its video.
//!
//! The picture is first turned and mirrored as the file says, and then as the
//! user chooses. It can be shown at another aspect ratio and cropped to
//! another shape. All of this happens while the picture is drawn, so a change
//! is visible immediately, also during a pause, and costs nothing for each
//! frame.
//!
//! 360° and 180° video shows a view out of the middle of a sphere instead,
//! which fills the block ([`Sphere`]).

use ::hdr::{ActiveArea, ColorFormat};
use gpui::{Bounds, Content, ContentTransform, Pixels, px, size};
use subtitles::YCbCr;

use crate::Orientation;
use crate::sphere::{Facing, Immersive, Projection, Sphere};
use crate::zoom::Zoom;

// Picture in Picture's, and the tests'.
#[cfg(any(target_os = "macos", test, feature = "testing"))]
#[path = "framing+macos.rs"]
mod macos;

/// A shape with a name for the menus.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ratio {
    /// The name, such as "16:9".
    pub name: &'static str,
    /// The width divided by the height.
    pub value: f32,
}

const fn ratio(name: &'static str, value: f32) -> Ratio {
    Ratio { name, value }
}

/// The aspect ratios that the user can choose instead of the ratio of the
/// video.
pub const ASPECT_RATIOS: [Ratio; 6] = [
    ratio("1:1", 1.0),
    ratio("4:3", 4.0 / 3.0),
    ratio("16:10", 16.0 / 10.0),
    ratio("16:9", 16.0 / 9.0),
    ratio("1.85:1", 1.85),
    ratio("2.35:1", 2.35),
];

/// The crop that removes the black bars of the current shot.
///
/// The metadata of Dolby Vision (level 5) says which part of the frame the
/// picture fills. This crop has no fixed shape, so its value is 0.
pub const BARS_CUT: Ratio = ratio("Black Bars", 0.0);

/// The crops that the user can choose.
pub const CROPS: [Ratio; 6] = [
    BARS_CUT,
    ratio("1:1", 1.0),
    ratio("4:3", 4.0 / 3.0),
    ratio("16:9", 16.0 / 9.0),
    ratio("1.85:1", 1.85),
    ratio("2.39:1", 2.39),
];

/// Returns the ratio after `current` in `ratios`, or the one before it if
/// `back` is `true`.
///
/// The order is a cycle. `None`, which means that the picture is not changed,
/// comes between the last and the first ratio.
pub fn step_ratio(current: Option<Ratio>, ratios: &[Ratio], back: bool) -> Option<Ratio> {
    let count = ratios.len() + 1;
    let at = ratio_place(current, ratios);
    let at = (if back { at + count - 1 } else { at + 1 }) % count;
    at.checked_sub(1).map(|at| ratios[at])
}

/// Returns the position of `current` in a list that starts with `None` and
/// continues with `ratios`.
///
/// The position is 0 for `None`, and for a ratio that is not in `ratios`.
pub fn ratio_place(current: Option<Ratio>, ratios: &[Ratio]) -> usize {
    current
        .and_then(|current| ratios.iter().position(|ratio| *ratio == current))
        .map_or(0, |at| at + 1)
}

/// The changes that the user made to the picture of a block.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Adjustments {
    /// The rotation and mirroring, which are applied after the orientation
    /// that the file gives.
    pub orientation: Orientation,
    /// The aspect ratio of the picture before it is turned. `None` keeps the
    /// ratio of the video.
    pub aspect: Option<Ratio>,
    /// The shape to crop the picture to after it is turned. The visible part
    /// is centered. [`BARS_CUT`] removes the black bars of the shot, and
    /// `None` shows the whole picture.
    pub crop: Option<Ratio>,
    /// How the picture covers the sphere around the viewer. `None` is what the
    /// file says.
    pub projection: Option<Projection>,
    /// The color format that the video is read as. `None` is what its label
    /// says.
    pub colors: Option<ColorFormat>,
}

/// How a picture of a certain size is shown, with all adjustments.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Framing {
    /// The width and height of the visible picture, in display pixels of the
    /// video.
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
    /// The sphere that its pictures cover, if they do.
    sphere: Option<Surrounding>,
}

/// How a framing shows a view into a sphere.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Surrounding {
    sphere: Sphere,
    projection: Projection,
    /// How the file's frames are turned, and how the viewer turned the view.
    stream: Orientation,
    viewer: Orientation,
    /// The size of the picture shown flat.
    flat: (f32, f32),
}

impl Framing {
    /// Creates the framing for a video with the display size `video`.
    ///
    /// The size is the one before the picture is turned, with the pixel aspect
    /// ratio applied. `stream` is the orientation that the file gives. Returns
    /// `None` if the width or height is 0.
    pub fn new(video: (u32, u32), stream: Orientation, adjustments: &Adjustments) -> Option<Self> {
        let (width, height) = (video.0 as f32, video.1 as f32);
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let width = adjustments
            .aspect
            .map_or(width, |aspect| height * aspect.value);
        let orientation = adjustments.orientation.after(stream);
        let (width, height) = if orientation.is_sideways() {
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
            sphere: None,
        })
    }

    /// Returns the framing for pictures that cover a sphere around the viewer,
    /// if `file` says so, or if the user chose a projection.
    ///
    /// `stream` and `adjustments` are the ones of [`new`](Self::new). The view
    /// into the sphere is as the user turned it. The aspect ratio and the crop
    /// have no effect on it.
    #[must_use]
    pub fn with_sphere(
        self,
        file: &Immersive,
        stream: Orientation,
        adjustments: &Adjustments,
    ) -> Self {
        let (width, height) = self.video;
        let upright = if stream.is_sideways() {
            (height, width)
        } else {
            (width, height)
        };
        let viewer = adjustments.orientation;
        let Some(sphere) = Sphere::new(adjustments.projection, file, upright) else {
            return self;
        };
        let (width, height) = sphere.natural_size();
        let size = if viewer.is_sideways() {
            (height, width)
        } else {
            (width, height)
        };
        let sphere = Some(Surrounding {
            sphere,
            projection: adjustments.projection.unwrap_or_else(|| file.projection()),
            stream,
            viewer,
            flat: self.size,
        });
        Self {
            size,
            sphere,
            ..self
        }
    }

    /// Returns the framing that shows the whole picture flat, also if it covers
    /// a sphere.
    #[must_use]
    pub fn flat(self) -> Self {
        Self {
            size: self.sphere.map_or(self.size, |sphere| sphere.flat),
            sphere: None,
            ..self
        }
    }

    /// Returns the projection that its pictures show with.
    pub fn projection(&self) -> Projection {
        (self.sphere).map_or(Projection::Flat, |sphere| sphere.projection)
    }

    /// Returns `true` if the framing shows a view into a sphere.
    pub fn is_sphere(&self) -> bool {
        self.sphere.is_some()
    }

    /// How its picture is turned, and the part of it kept, as something laid
    /// on it is: a view into a sphere is upright and whole.
    fn laid(&self) -> (Orientation, (f32, f32)) {
        match self.sphere {
            Some(_) => (Orientation::UPRIGHT, (1.0, 1.0)),
            None => (self.orientation, self.kept),
        }
    }

    /// Returns the framing without the black bars of the shot, if the crop is
    /// [`BARS_CUT`].
    ///
    /// `active` is the part of the frame that the picture of the shot fills.
    /// The visible part is always centered. With another crop, or without
    /// `active`, the framing does not change.
    #[must_use]
    pub fn with_bars(self, active: Option<ActiveArea>) -> Self {
        let cuts = self.cuts_bars && !self.is_sphere();
        let Some(active) = active.filter(|_| cuts) else {
            return self;
        };
        let [left, top, right, bottom] = active.edges();
        let (across, down) = (right - left, bottom - top);
        let kept = if self.orientation.is_sideways() {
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

    /// Returns the framing for pictures with the Y'CbCr encoding `ycbcr`. Use
    /// `None` for RGB pictures.
    #[must_use]
    pub fn with_ycbcr(self, ycbcr: Option<YCbCr>) -> Self {
        Self { ycbcr, ..self }
    }

    /// Returns where to draw the picture in `bounds`.
    ///
    /// The picture is centered. It fits inside `bounds`, or covers them
    /// completely if `cover` is `true`. A view into a sphere has any shape, so
    /// it always fills them.
    pub fn fit(&self, bounds: Bounds<Pixels>, cover: bool) -> Bounds<Pixels> {
        if self.is_sphere() {
            return bounds;
        }
        fit(bounds, self.size, cover)
    }

    /// Returns the orientation of the picture, from the file and the user
    /// together.
    pub fn orientation(&self) -> Orientation {
        self.orientation
    }

    /// Returns the width and height of the whole decoded picture, if its
    /// visible part is drawn at `shown`.
    ///
    /// The size is the one before the picture is turned, and includes the
    /// cropped parts.
    pub fn decoded(&self, shown: Bounds<Pixels>) -> (f32, f32) {
        let (orientation, kept) = self.laid();
        let (width, height) = (
            f32::from(shown.size.width) / kept.0,
            f32::from(shown.size.height) / kept.1,
        );
        if orientation.is_sideways() {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// Returns how to sample the decoded picture, so that it is drawn turned
    /// and cropped.
    ///
    /// A picture that covers a sphere is drawn flat with it, as the picture for
    /// one eye. Its size is [`content_size`](Self::content_size).
    pub fn content(&self) -> ContentTransform {
        let Some(Surrounding { sphere, stream, .. }) = self.sphere else {
            return sampling(self.orientation, self.kept);
        };
        let whole = sampling(stream, (1.0, 1.0));
        let [left, top, width, height] = sphere.eye();
        ContentTransform {
            origin: std::array::from_fn(|i| {
                whole.origin[i] + left * whole.across[i] + top * whole.down[i]
            }),
            across: whole.across.map(|step| step * width),
            down: whole.down.map(|step| step * height),
        }
    }

    /// Returns the width and height of what [`content`](Self::content) shows.
    pub fn content_size(&self) -> (f32, f32) {
        (self.sphere).map_or(self.size, |sphere| sphere.sphere.eye_size())
    }

    /// Returns what the picture shows in an area with the size `shown`: the
    /// part of it that the framing keeps, or the view into the sphere that it
    /// covers, in the direction `facing`, at `zoom`.
    pub fn seen(&self, facing: Facing, zoom: &Zoom, shown: (f32, f32)) -> Content {
        let content = Content::from(self.content());
        match self.sphere {
            None => content,
            Some(Surrounding { sphere, viewer, .. }) => Content {
                sphere: sphere.view(facing, zoom, shown, viewer),
                ..content
            },
        }
    }

    /// Returns `facing` after a drag moved the view into the sphere by `by`,
    /// in an area with the size `shown`. The direction stays where the picture
    /// covers the sphere, and it is the front for a flat picture.
    pub fn moved(&self, facing: Facing, by: (f32, f32), zoom: &Zoom, shown: (f32, f32)) -> Facing {
        self.sphere
            .map_or_else(Facing::default, |Surrounding { sphere, viewer, .. }| {
                sphere.moved(facing, by, zoom, shown, viewer)
            })
    }

    /// Returns the size of a picture of the view into the sphere, with the
    /// shape of `shown`: as large as the detail in its middle, but not smaller
    /// than `shown`. `None` for a flat picture.
    pub fn view_size(&self, zoom: &Zoom, shown: (f32, f32)) -> Option<(f32, f32)> {
        let (width, height) = self.sphere?.sphere.detailed_size(zoom, shown);
        Some((width.max(shown.0), height.max(shown.1)))
    }

    /// Returns where a part of the decoded picture is shown, and how to sample
    /// a picture of only that part.
    ///
    /// `rect` is the part as `[x, y, width, height]`, in fractions of the
    /// decoded picture. The result has the same form, in fractions of the
    /// visible picture. Values below 0 or above 1 are in the cropped area.
    /// Bitmap subtitles are placed with this.
    pub fn place(&self, rect: [f32; 4]) -> ([f32; 4], ContentTransform) {
        let [x, y, width, height] = rect;
        let (orientation, kept) = self.laid();
        let m = orientation.matrix();
        let (fx, fy) = kept;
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
        (placed, sampling(orientation, (1.0, 1.0)))
    }
}

/// Subtitles are placed on the visible picture.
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
        Some(match self.sphere {
            Some(_) => self.size,
            None => self.video,
        })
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

/// Returns where to draw a picture of the given size in `bounds`, centered.
///
/// The picture fits inside `bounds`, or covers them completely if `cover` is
/// `true`. If the difference in shape is less than one pixel, the picture
/// fills `bounds` exactly. This happens in a window that was sized for the
/// video, because a window has a size in whole pixels.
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
