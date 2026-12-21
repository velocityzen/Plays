//! Plays: backdrops, which show under an element what is drawn under it,
//! and what the system does behind a see-through window under them (see
//! `Styled::backdrop`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{DrawOrder, Primitive, Scene};
use crate::{Bounds, ContentMask, Corners, Hsla, Pixels, ScaledPixels, Size, point};

/// Plays: how an element's backdrop shows what is drawn under it, behind
/// its own background and children: blurred, its colors and brightness
/// changed, bent along the edge like glass, with a rim of light and a glow
/// of the colors around it (see `Styled::backdrop`). Where the window
/// under it is clear, as see-through, what's behind the window shows
/// through it, as much as its brightness and tint let it, sharp unless it
/// asks the system to blur it or lay its glass under it (`behind`), and
/// nothing glows.
/// Renderers that can't read back what they drew (Windows) leave it out.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BackdropStyle {
    /// How far what's under it is blurred, about the blur's radius. Even 0
    /// blurs it a little, as it is read at half the window's resolution.
    pub blur: Pixels,
    /// How colorful it is: 1 as it is, 0 gray, more to brighten colors.
    pub saturation: f32,
    /// What its brightness is multiplied by.
    pub brightness: f32,
    /// A color laid over it, as far as the color's alpha says.
    pub tint: Hsla,
    /// How far it is the average color around each point (from about the
    /// window's 1/64th) rather than what is right under it: 1 shows only
    /// that, a tint of the colors around.
    pub average: f32,
    /// How far, at the most, the edge bends what shows through it toward
    /// the outside, as the rim of a lens does.
    pub refraction: Pixels,
    /// How wide the band along the edge is that bends, catches the light
    /// and glows.
    pub edge: Pixels,
    /// How bright the rim of light along the edge is, brightest where it
    /// faces the top left or the bottom right.
    pub rim: f32,
    /// How strongly the colors around it glow inside its edge and color
    /// the rim.
    pub glow: f32,
    /// What glows in place of the colors around, as far as its alpha says:
    /// all of it glows over a clear window too.
    #[serde(default)]
    pub glow_color: Hsla,
    /// How far the glow spills outside the element.
    pub halo: Pixels,
    /// How far it covers what's under it.
    pub opacity: f32,
    /// What the system does to what's behind the window, where it shows
    /// through, where the system can (see `Behind`, `BehindRegion`).
    #[serde(default)]
    pub behind: Behind,
}

/// Plays: what the system does to what's behind a see-through window, under
/// a backdrop, where it shows through (`BackdropStyle::behind`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Behind {
    /// Nothing: it shows sharp, darkened and tinted as the backdrop is.
    #[default]
    Sharp,
    /// It's blurred: on macOS, and on Linux under KWin.
    Blurred,
    /// The system's glass is laid under the backdrop, bending what's behind
    /// along its edge, softening it and catching the light: on macOS 26
    /// and later. Elsewhere it's blurred, as `Blurred` is.
    Glass,
}

impl Behind {
    /// It as a backdrop primitive keeps it.
    fn code(self) -> u32 {
        match self {
            Self::Sharp => 0,
            Self::Blurred => 1,
            Self::Glass => 2,
        }
    }

    /// The one a backdrop primitive keeps as `code`.
    fn of_code(code: u32) -> Self {
        match code {
            1 => Self::Blurred,
            2 => Self::Glass,
            _ => Self::Sharp,
        }
    }
}

impl Default for BackdropStyle {
    fn default() -> Self {
        Self {
            blur: Pixels::ZERO,
            saturation: 1.,
            brightness: 1.,
            tint: Hsla::transparent_black(),
            average: 0.,
            refraction: Pixels::ZERO,
            edge: Pixels::ZERO,
            rim: 0.,
            glow: 0.,
            glow_color: Hsla::transparent_black(),
            halo: Pixels::ZERO,
            opacity: 1.,
            behind: Behind::Sharp,
        }
    }
}

/// Plays: how many times what's under backdrops is halved, to 1/64th.
pub(crate) const BACKDROP_LEVELS: usize = 6;

/// Plays: an element's backdrop (see `BackdropStyle`). Renderers copy what
/// they drew so far around a batch of them, halve it again and again
/// (`BACKDROP_LEVELS`), and draw each from those.
#[derive(Debug, Clone)]
#[repr(C)]
pub(crate) struct Backdrop {
    pub order: DrawOrder,
    pub pad: u32,
    /// Where it draws: its shape, and the halo around it.
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    /// The element's shape.
    pub shape: Bounds<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
    pub tint: Hsla,
    pub glow_color: Hsla,
    pub corner_smoothing: f32,
    pub blur: ScaledPixels,
    pub saturation: f32,
    pub brightness: f32,
    pub average: f32,
    pub refraction: ScaledPixels,
    pub edge: ScaledPixels,
    pub rim: f32,
    pub glow: f32,
    pub halo: ScaledPixels,
    pub opacity: f32,
    /// What the system does to what's behind the window under it, as
    /// `Behind::code` numbers it, for the platform
    /// (`Scene::behind_regions`), which shaders don't read. It keeps the
    /// size a multiple of 8, as WGSL lays the struct out.
    pub behind: u32,
}

impl From<Backdrop> for Primitive {
    fn from(backdrop: Backdrop) -> Self {
        Primitive::Backdrop(backdrop)
    }
}

impl Backdrop {
    /// A backdrop for an element of `bounds` and `corner_radii`, inside
    /// `content_mask`, as `style` says and `opacity` (the element's) fades
    /// it, at `scale_factor`.
    pub(crate) fn new(
        bounds: Bounds<Pixels>,
        corner_radii: Corners<Pixels>,
        corner_smoothing: f32,
        style: BackdropStyle,
        content_mask: ContentMask<Pixels>,
        opacity: f32,
        scale_factor: f32,
    ) -> Self {
        let halo = style.halo.max(Pixels::ZERO);
        Self {
            order: 0,
            pad: 0,
            bounds: bounds.dilate(halo).scale(scale_factor),
            content_mask: content_mask.scale(scale_factor),
            shape: bounds.scale(scale_factor),
            corner_radii: corner_radii.scale(scale_factor),
            tint: style.tint,
            glow_color: style.glow_color,
            corner_smoothing,
            blur: style.blur.scale(scale_factor),
            saturation: style.saturation,
            brightness: style.brightness,
            average: style.average,
            refraction: style.refraction.scale(scale_factor),
            edge: style.edge.scale(scale_factor),
            rim: style.rim,
            glow: style.glow,
            halo: halo.scale(scale_factor),
            opacity: style.opacity * opacity,
            behind: style.behind.code(),
        }
    }

    /// What the system does to what's behind the window under it.
    pub(crate) fn behind(&self) -> Behind {
        Behind::of_code(self.behind)
    }

    /// How far around where it draws a backdrop reads what's under it: as
    /// far as its edge bends, and as far as the coarsest level it reads
    /// does. It blends that level's texels a texel and a half around, each
    /// made from the level before up to three of its texels around, and so
    /// on down to the frame (see `backdrop_level_region`).
    pub(crate) fn reach(&self) -> ScaledPixels {
        let last = BACKDROP_LEVELS - 1;
        let level = if self.average > 0. || self.glow > 0. {
            // The colors around.
            last
        } else {
            let lod = (self.blur.0.max(2.).log2() - 1.).clamp(0., last as f32);
            lod.ceil() as usize
        };
        let texel = (2u32 << level) as f32;
        ScaledPixels(self.refraction.0.max(0.) + 5.5 * texel)
    }

    /// Where a batch of backdrops draws, in device pixels, with room for
    /// how far their edges bend what shows through them. None if empty.
    #[cfg_attr(
        all(
            any(target_os = "linux", target_os = "freebsd"),
            not(any(feature = "x11", feature = "wayland"))
        ),
        allow(dead_code)
    )]
    pub(crate) fn region(backdrops: &[Backdrop]) -> Option<Bounds<ScaledPixels>> {
        backdrops
            .iter()
            .map(|backdrop| {
                backdrop
                    .bounds
                    .intersect(&backdrop.content_mask.bounds)
                    .dilate(ScaledPixels(backdrop.refraction.0.max(0.)))
            })
            .reduce(|region, bounds| region.union(&bounds))
            .filter(|region| !region.is_empty())
    }
}

/// Plays: where the system blurs what's behind a see-through window, or lays
/// its glass over it, under a backdrop that asks it to
/// (`BackdropStyle::behind`), in the window's logical pixels: as much of
/// its shape as shows. See `Scene::behind_regions` and
/// `PlatformWindow::set_behind_regions`.
#[derive(Clone, Debug, PartialEq)]
pub struct BehindRegion {
    /// Where it is.
    pub bounds: Bounds<Pixels>,
    /// Each corner's radius, none where a side by it is clipped.
    pub corner_radii: Corners<Pixels>,
    /// How far its corners are smoothed, as its backdrop's are.
    pub corner_smoothing: f32,
    /// How far it covers what's under it, as its backdrop does.
    pub opacity: f32,
    /// What's done to it: blurred or under glass, never left sharp.
    pub behind: Behind,
}

impl BehindRegion {
    /// Rectangles covering it, top to bottom, at `scale`, in whole pixels, its rounded
    /// corners stepped a row of pixels at a time: left, top, width and
    /// height of each, for a compositor that takes only rectangles, as
    /// KWin's blur does.
    pub fn rects(&self, scale: f32) -> Vec<[i32; 4]> {
        let pixel = |at: Pixels| (at.0 * scale).round() as i32;
        let (left, top) = (pixel(self.bounds.left()), pixel(self.bounds.top()));
        let (right, bottom) = (pixel(self.bounds.right()), pixel(self.bounds.bottom()));
        let (width, height) = (right - left, bottom - top);
        if width <= 0 || height <= 0 {
            return Vec::new();
        }
        let most = width.min(height) as f32 / 2.;
        let radius = |radius: Pixels| (radius.0 * scale).clamp(0., most);
        let radii = &self.corner_radii;
        let [top_left, top_right, bottom_right, bottom_left] = [
            radii.top_left,
            radii.top_right,
            radii.bottom_right,
            radii.bottom_left,
        ]
        .map(radius);
        // How far in from its side the `row`th row from a corner's edge
        // starts, along the circle through its middle.
        let inset = |radius: f32, row: i32| {
            let up = radius - row as f32 - 0.5;
            if up <= 0. {
                0
            } else {
                (radius - (radius * radius - up * up).max(0.).sqrt()).round() as i32
            }
        };
        let row = |y: i32, from: i32, (left_radius, right_radius): (f32, f32)| {
            let (start, end) = (
                left + inset(left_radius, from),
                right - inset(right_radius, from),
            );
            [start, y, end - start, 1]
        };
        let top_rows = top_left.max(top_right).ceil() as i32;
        let bottom_rows = (bottom_left.max(bottom_right).ceil() as i32).min(height - top_rows);
        let mut rects: Vec<_> = (0..top_rows)
            .map(|from| row(top + from, from, (top_left, top_right)))
            .collect();
        let middle = height - top_rows - bottom_rows;
        if middle > 0 {
            rects.push([left, top + top_rows, width, middle]);
        }
        rects.extend(
            (0..bottom_rows)
                .rev()
                .map(|from| row(bottom - 1 - from, from, (bottom_left, bottom_right))),
        );
        rects
    }

    /// The rects of `regions` KWin blurs, at `scale`: those under glass
    /// too, as it has no glass, and as its blur has no strength, from
    /// halfway as a region fades in or out.
    pub fn kwin_rects(regions: &[BehindRegion], scale: f32) -> Vec<[i32; 4]> {
        (regions.iter())
            .filter(|region| region.opacity >= 0.5)
            .flat_map(|region| region.rects(scale))
            .collect()
    }
}

impl Scene {
    /// Plays: where this frame blurs what's behind the window or lays glass
    /// over it, at `scale_factor`, in the order its backdrops are drawn:
    /// each one's shape that asks for either, within its content mask,
    /// unless none of it shows or it's faded out.
    pub fn behind_regions(&self, scale_factor: f32) -> Vec<BehindRegion> {
        let unscaled = |at: ScaledPixels| Pixels(at.0 / scale_factor);
        self.backdrops
            .iter()
            .filter(|backdrop| backdrop.behind() != Behind::Sharp && backdrop.opacity > 0.)
            .filter_map(|backdrop| {
                let (shape, mask) = (backdrop.shape, backdrop.content_mask.bounds);
                let shown = shape.intersect(&mask);
                if shown.is_empty() {
                    return None;
                }
                // Which sides of it show whole.
                let left = mask.left() <= shape.left();
                let right = mask.right() >= shape.right();
                let top = mask.top() <= shape.top();
                let bottom = mask.bottom() >= shape.bottom();
                let radii = backdrop.corner_radii;
                let corner = |whole: bool, radius: ScaledPixels| {
                    if whole {
                        unscaled(radius)
                    } else {
                        Pixels::ZERO
                    }
                };
                Some(BehindRegion {
                    bounds: Bounds::new(
                        point(unscaled(shown.origin.x), unscaled(shown.origin.y)),
                        Size::new(unscaled(shown.size.width), unscaled(shown.size.height)),
                    ),
                    corner_radii: Corners {
                        top_left: corner(top && left, radii.top_left),
                        top_right: corner(top && right, radii.top_right),
                        bottom_right: corner(bottom && right, radii.bottom_right),
                        bottom_left: corner(bottom && left, radii.bottom_left),
                    },
                    corner_smoothing: backdrop.corner_smoothing,
                    opacity: backdrop.opacity,
                    behind: backdrop.behind(),
                })
            })
            .collect()
    }
}

/// Plays: the part of a `level` of what's under backdrops to make for a
/// batch drawing in `region` (see `Backdrop::region`), in the viewport's
/// pixels, inside the viewport of `width` by `height`. Backdrops read a
/// level a texel and a half around where they draw, and each level reads
/// the one before up to three of its texels around it, so a level reaches
/// as far out as the levels after it need, and a texel more.
#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
pub(crate) fn backdrop_level_region(
    region: Bounds<ScaledPixels>,
    level: usize,
    width: f32,
    height: f32,
) -> [f32; 4] {
    let texel = (2u32 << level) as f32;
    let last_texel = (2u32 << (BACKDROP_LEVELS - 1)) as f32;
    // Three texels of each level from this one to the last, from 2^(level
    // + 1) to 2^BACKDROP_LEVELS, and one of this level.
    let margin = 3. * (2. * last_texel - texel) + texel;
    let left = (region.origin.x.0 - margin).floor().clamp(0., width);
    let top = (region.origin.y.0 - margin).floor().clamp(0., height);
    let right = (region.origin.x.0 + region.size.width.0 + margin)
        .ceil()
        .clamp(0., width);
    let bottom = (region.origin.y.0 + region.size.height.0 + margin)
        .ceil()
        .clamp(0., height);
    [left, top, right - left, bottom - top]
}

/// Plays: the size of a level of what's under backdrops, `level` from 0
/// (half the viewport) to `BACKDROP_LEVELS` - 1.
#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
pub(crate) fn backdrop_level_size(width: u32, height: u32, level: usize) -> (u32, u32) {
    let texel = 2u32 << level;
    (width.div_ceil(texel).max(1), height.div_ceil(texel).max(1))
}

#[cfg(test)]
#[path = "tests/backdrop.rs"]
mod tests;
