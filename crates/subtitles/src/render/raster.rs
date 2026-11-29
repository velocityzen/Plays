//! Subtitles drawn into pixels by Plays rather than by gpui: into
//! screenshots, and into the frames Picture in Picture shows. Text is laid
//! out as on a block showing just the picture, `TEXT_HEIGHT` pixels tall,
//! then drawn at the size of the pixels with the glyphs gpui draws on
//! screen, clipped lines only within or outside their rectangles, and as
//! much as their drawings cover each pixel or don't; bitmaps are stretched
//! over where the stream places them.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{
    Bounds, ContentTransform, FontId, GlyphId, GlyphRaster, Hsla, LineGlyph, Pixels, Rgba,
    SharedString, TextSystem, Window, point, px, size,
};

use crate::ass::{Edge, coverage};
use crate::bitmap::Image;
use crate::cue::CueContent;
use crate::render::Places;
use crate::render::layout::{self, Framing, TextMark, TextPlace};
use crate::render::theme::TEXT_HEIGHT;
use crate::style::SubtitleStyle;

/// Something text subtitles draw.
pub enum Paint {
    /// A rounded box behind a row of text.
    Box {
        bounds: Bounds<Pixels>,
        radius: Pixels,
        color: Hsla,
    },
    Glyph(LineGlyph),
    /// Paints that show only within `bounds`, or (`inverse`) only outside
    /// them.
    Clipped {
        bounds: Bounds<Pixels>,
        inverse: bool,
        paints: Vec<Paint>,
    },
    /// Paints that show only within the shape `edges` outline, or
    /// (`inverse`) only outside it, as much as it covers each pixel.
    Shaped {
        edges: Arc<[Edge]>,
        inverse: bool,
        paints: Vec<Paint>,
    },
    /// Paints that make one shape, `grown` by an ellipse as wide across and
    /// down: drawn apart, each pixel in the color of the paint that covers
    /// it most, an emoji by its outline, cut out where `cut` covers it, and
    /// laid over what's under it once.
    Shape {
        paints: Vec<Paint>,
        grown: [f32; 2],
        cut: Vec<Paint>,
    },
}

/// Lay out the text of `cues` for a picture shown at `picture` size (as
/// `framing` shows it, if known), as on a block showing just that
/// picture, `TEXT_HEIGHT` pixels tall; those of an ASS or SSA track's
/// lines that collide where `places` had them, if they still can be and
/// it's laid out as before.
pub fn text_overlay(
    cues: &[Arc<CueContent>],
    style: &SubtitleStyle,
    font: &SharedString,
    picture: (f32, f32),
    framing: Option<&dyn Framing>,
    places: &mut Places,
    window: &mut Window,
) -> Vec<Paint> {
    let (width, height) = picture;
    if width <= 0.0 || height <= 0.0 || cues.iter().all(|cue| cue.texts.is_empty()) {
        return Vec::new();
    }
    let bounds = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(TEXT_HEIGHT * width / height), px(TEXT_HEIGHT)),
    };
    let style = style.clamped();
    let place = TextPlace {
        picture: bounds,
        framing,
        visible: bounds,
        area: bounds,
        controls_top: None,
        in_pixels: true,
    };
    let family = layout::family(&style, font);
    let mut paints = Vec::new();
    for mark in layout::text_marks(cues, &style, &family, &place, places, window) {
        add_paints(mark, &mut paints);
    }
    paints
}

/// What `mark` paints, added to `paints`.
fn add_paints(mark: TextMark, paints: &mut Vec<Paint>) {
    match mark {
        TextMark::Background {
            bounds,
            radius,
            color,
        } => paints.push(Paint::Box {
            bounds,
            radius,
            color,
        }),
        TextMark::Line {
            line,
            area,
            line_height,
            align,
            lowered,
        } => paints.extend(
            line.glyphs(
                area.origin + point(px(0.), lowered),
                line_height,
                align,
                Some(area),
            )
            .into_iter()
            .map(Paint::Glyph),
        ),
        TextMark::Clipped {
            bounds,
            inverse,
            marks,
        } => {
            let mut clipped = Vec::new();
            for mark in marks {
                add_paints(mark, &mut clipped);
            }
            paints.push(Paint::Clipped {
                bounds,
                inverse,
                paints: clipped,
            });
        }
        TextMark::Shaped {
            edges,
            inverse,
            marks,
        } => {
            let mut shaped = Vec::new();
            for mark in marks {
                add_paints(mark, &mut shaped);
            }
            paints.push(Paint::Shaped {
                edges,
                inverse,
                paints: shaped,
            });
        }
        TextMark::Shape { marks, grown, cut } => {
            let mut shape = Vec::new();
            for mark in marks {
                add_paints(mark, &mut shape);
            }
            let mut cutting = Vec::new();
            for mark in cut {
                add_paints(mark, &mut cutting);
            }
            cutting.retain_mut(cuts);
            paints.push(Paint::Shape {
                paints: shape,
                grown,
                cut: cutting,
            });
        }
    }
}

/// Whether `paint` cuts out a shape under it, being in a color that isn't
/// opaque, as a see-through or fading fill is; made opaque, as it cuts
/// wholly where it covers.
fn cuts(paint: &mut Paint) -> bool {
    let color = match paint {
        Paint::Box { color, .. } => color,
        Paint::Glyph(glyph) => &mut glyph.color,
        Paint::Clipped { .. } | Paint::Shaped { .. } | Paint::Shape { .. } => return false,
    };
    let see_through = color.a < 1.0;
    color.a = 1.0;
    see_through
}

/// Pixels subtitles can be drawn into.
pub trait Target {
    /// Width and height, in pixels.
    fn size(&self) -> (usize, usize);

    /// An sRGB color in these pixels' signal.
    fn signal(&self, srgb: [f32; 3]) -> [f32; 3];

    /// Lay `signal` over the pixel at `x`, `y` with `alpha`.
    fn blend(&mut self, x: usize, y: usize, signal: [f32; 3], alpha: f32);
}

/// Draw a BGRA image (straight alpha) stretched over `rect`, in fractions
/// of the target, sampled the way `sampling` says (as `Framing::place`
/// gives it for a turned picture).
pub fn draw_image(
    target: &mut impl Target,
    image: &Image,
    rect: [f32; 4],
    sampling: ContentTransform,
) {
    let bytes = image.bgra();
    let (image_width, image_height) = image.size();
    let (image_width, image_height) = (image_width as usize, image_height as usize);
    if image_width == 0 || image_height == 0 || bytes.len() < image_width * image_height * 4 {
        return;
    }
    let (target_width, target_height) = target.size();
    let [x, y, width, height] = rect;
    let (left, top) = (x * target_width as f32, y * target_height as f32);
    let (width, height) = (width * target_width as f32, height * target_height as f32);
    if width <= 0.0 || height <= 0.0 {
        return;
    }
    let ContentTransform {
        origin,
        across,
        down,
    } = sampling;
    let columns = span(left, width, target_width);
    for row in span(top, height, target_height) {
        let v = (row as f32 + 0.5 - top) / height;
        for column in columns.clone() {
            let u = (column as f32 + 0.5 - left) / width;
            let sx = origin[0] + u * across[0] + v * down[0];
            let sy = origin[1] + u * across[1] + v * down[1];
            let [b, g, r, a] = bilinear(
                sx * image_width as f32 - 0.5,
                sy * image_height as f32 - 0.5,
                image_width,
                image_height,
                |x, y| {
                    // Premultiplied while blending neighbours, so clear
                    // pixels' colors don't bleed in.
                    let pixel = &bytes[(y * image_width + x) * 4..][..4];
                    let a = f32::from(pixel[3]) / 255.0;
                    let c = |i: usize| f32::from(pixel[i]) / 255.0 * a;
                    [c(0), c(1), c(2), a]
                },
            );
            if a > 0.0 {
                let signal = target.signal([r / a, g / a, b / a]);
                target.blend(column, row, signal, a);
            }
        }
    }
}

/// Draw text subtitles laid out `TEXT_HEIGHT` tall, scaled to the target.
pub fn draw_text(target: &mut impl Target, paints: &[Paint], text_system: &TextSystem) {
    let mut drawing = Drawing {
        scale: target.size().1 as f32 / TEXT_HEIGHT,
        glyphs: GlyphCache::default(),
        shapes: Shapes::default(),
        edges: Vec::new(),
        silhouettes: false,
        text_system,
    };
    drawing.draw(target, paints);
}

/// Paints being drawn at `scale` times the size they're given at, with
/// the glyphs rasterized, room for the shapes drawn apart so far and for
/// the edges of a drawing paints are clipped to, an emoji by its outline
/// (`silhouettes`) while one is.
struct Drawing<'a> {
    scale: f32,
    glyphs: GlyphCache,
    shapes: Shapes,
    edges: Vec<Edge>,
    silhouettes: bool,
    text_system: &'a TextSystem,
}

impl Drawing<'_> {
    fn draw(&mut self, target: &mut dyn Target, paints: &[Paint]) {
        let scale = self.scale;
        for paint in paints {
            match paint {
                Paint::Box {
                    bounds,
                    radius,
                    color,
                } => fill_rounded(target, *bounds, f32::from(*radius), *color, scale),
                Paint::Glyph(glyph) => {
                    let silhouette = self.silhouettes;
                    if let Some((origin, raster)) = self.glyphs.get(glyph, scale, self.text_system)
                    {
                        draw_glyph(target, origin, raster, glyph, silhouette);
                    }
                }
                Paint::Clipped {
                    bounds,
                    inverse,
                    paints,
                } => {
                    let mut clipped = Clipped {
                        target: &mut *target,
                        rect: [
                            f32::from(bounds.left()) * scale,
                            f32::from(bounds.top()) * scale,
                            f32::from(bounds.right()) * scale,
                            f32::from(bounds.bottom()) * scale,
                        ],
                        inverse: *inverse,
                    };
                    self.draw(&mut clipped, paints);
                }
                Paint::Shaped {
                    edges,
                    inverse,
                    paints,
                } => {
                    let mut scaled = std::mem::take(&mut self.edges);
                    scaled.clear();
                    scaled.extend(
                        edges
                            .iter()
                            .map(|edge| edge.map(|end| end.map(|at| at * scale))),
                    );
                    let mut shaped = Shaped::new(&mut *target, scaled, *inverse);
                    self.draw(&mut shaped, paints);
                    self.edges = shaped.edges;
                }
                Paint::Shape { paints, grown, cut } => self.shape(target, paints, *grown, cut),
            }
        }
    }

    /// Draw `paints` apart as one shape, grown `grown` across and down,
    /// cut out where `cut` covers it, and lay it over `target` once.
    fn shape(&mut self, target: &mut dyn Target, paints: &[Paint], grown: [f32; 2], cut: &[Paint]) {
        let grown = grown.map(|width| (width * self.scale).max(0.0));
        let Some([left, top, right, bottom]) = self.extent(paints) else {
            return;
        };
        // As far as it grows, and a pixel more for its soft edges.
        let [across, down] = grown.map(|width| width + 1.0);
        let (width, height) = target.size();
        let within = |at: f32, limit: usize| (at.max(0.0) as usize).min(limit);
        let rect = [
            within((left - across).floor(), width),
            within((top - down).floor(), height),
            within((right + across).ceil(), width),
            within((bottom + down).ceil(), height),
        ];
        if rect[0] >= rect[2] || rect[1] >= rect[3] {
            return;
        }
        let mut shapes = std::mem::take(&mut self.shapes);
        let silhouettes = std::mem::replace(&mut self.silhouettes, true);
        shapes.shape.clear(target.size(), rect);
        self.draw(&mut shapes.shape, paints);
        shapes.grow(grown);
        let cut = !cut.is_empty() && {
            shapes.cut.clear(target.size(), rect);
            self.draw(&mut shapes.cut, cut);
            true
        };
        self.silhouettes = silhouettes;
        shapes.lay(target, cut);
        self.shapes = shapes;
    }

    /// The pixels `paints` cover at most, as their left, top, right and
    /// bottom edges; none if they've nothing to cover them with.
    fn extent(&mut self, paints: &[Paint]) -> Option<[f32; 4]> {
        let scale = self.scale;
        let mut extent: Option<[f32; 4]> = None;
        for paint in paints {
            let covered =
                match paint {
                    Paint::Box { bounds, .. } => Some([
                        f32::from(bounds.left()) * scale,
                        f32::from(bounds.top()) * scale,
                        f32::from(bounds.right()) * scale,
                        f32::from(bounds.bottom()) * scale,
                    ]),
                    Paint::Glyph(glyph) => self.glyphs.get(glyph, scale, self.text_system).map(
                        |((left, top), raster)| {
                            let (left, top) = (left as f32, top as f32);
                            let (width, height) = (raster.size.width.0, raster.size.height.0);
                            [left, top, left + width as f32, top + height as f32]
                        },
                    ),
                    Paint::Clipped { paints, .. }
                    | Paint::Shaped { paints, .. }
                    | Paint::Shape { paints, .. } => self.extent(paints),
                };
            extent = match (extent, covered) {
                (Some([l, t, r, b]), Some([left, top, right, bottom])) => {
                    Some([l.min(left), t.min(top), r.max(right), b.max(bottom)])
                }
                (extent, covered) => extent.or(covered),
            };
        }
        extent
    }
}

/// Shapes drawn apart before they're laid over a target, and room to grow
/// them in: kept from one shape to the next, so they're allocated once.
#[derive(Default)]
struct Shapes {
    shape: Layer,
    /// What cuts the shape out.
    cut: Layer,
    grown: Vec<u16>,
    row: Vec<u16>,
    blocks: Vec<u16>,
    signals: Vec<[f32; 3]>,
}

impl Shapes {
    /// Grow `shape` by an ellipse `across` and `down` pixels wide: each
    /// pixel the most of those within it, those just past its edge by as
    /// much as it reaches them. Each row it reaches is worked out once,
    /// for rows as far above and below.
    fn grow(&mut self, [across, down]: [f32; 2]) {
        if across <= 0.0 && down <= 0.0 {
            return;
        }
        let width = self.shape.width();
        let pixels = &self.shape.pixels;
        let height = pixels.len() / width;
        self.grown.clear();
        self.grown.resize(pixels.len(), 0);
        for (from, row) in pixels.chunks_exact(width).enumerate() {
            if row.iter().all(|&pixel| pixel == 0) {
                continue;
            }
            for rows in 0..=down.ceil() as usize {
                let (half, weight) = ellipse_row(rows as f32, across, down);
                if weight <= 0.0 {
                    continue;
                }
                let (whole, part) = (half.floor() as usize, half.fract());
                row_most(row, whole, &mut self.row, &mut self.blocks);
                if part > 0.0 {
                    for (x, most) in self.row.iter_mut().enumerate() {
                        let before = x.checked_sub(whole + 1).map_or(0, |at| row[at]);
                        let after = row.get(x + whole + 1).copied().unwrap_or(0);
                        *most = (*most).max(scaled(before.max(after), part));
                    }
                }
                if weight < 1.0 {
                    for most in &mut self.row {
                        *most = scaled(*most, weight);
                    }
                }
                let above = from.checked_sub(rows);
                let below = Some(from + rows).filter(|&to| rows > 0 && to < height);
                for to in above.into_iter().chain(below) {
                    let grown = &mut self.grown[to * width..(to + 1) * width];
                    for (grown, &most) in grown.iter_mut().zip(&self.row) {
                        *grown = (*grown).max(most);
                    }
                }
            }
        }
        std::mem::swap(&mut self.shape.pixels, &mut self.grown);
    }

    /// Lay `shape` over `target`, each pixel once, cut out where the
    /// `cut` layer covers it if it's `cut`.
    fn lay(&mut self, target: &mut dyn Target, cut: bool) {
        self.signals.clear();
        let colors = self.shape.colors.iter();
        self.signals.extend(colors.map(|&srgb| target.signal(srgb)));
        let [left, top, ..] = self.shape.rect;
        let width = self.shape.width();
        for (at, &pixel) in self.shape.pixels.iter().enumerate() {
            let mut alpha = covered(pixel);
            if cut {
                alpha *= 1.0 - covered(self.cut.pixels[at]);
            }
            if alpha > 0.0 {
                let signal = self.signals[usize::from(pixel & 0xff)];
                target.blend(left + at % width, top + at / width, signal, alpha);
            }
        }
    }
}

/// How far across an ellipse `across` and `down` wide reaches `rows` down
/// from its middle, and how much of that row it covers: all within it, the
/// part of a row past its top or bottom it reaches.
fn ellipse_row(rows: f32, across: f32, down: f32) -> (f32, f32) {
    if rows <= down {
        let tall = if down > 0.0 { rows / down } else { 0.0 };
        (across * (1.0 - tall * tall).max(0.0).sqrt(), 1.0)
    } else {
        (0.0, (down + 1.0 - rows).max(0.0))
    }
}

/// The most of `row` within `reach` of each of its pixels, nothing past
/// its ends, into `most`, by van Herk and Gil-Werman's way: in `blocks`,
/// the row with `reach` nothing either side, in blocks as wide as the
/// reach both ways, and the most from the start of each block to each
/// pixel, and from each pixel to its end.
fn row_most(row: &[u16], reach: usize, most: &mut Vec<u16>, blocks: &mut Vec<u16>) {
    most.clear();
    if reach == 0 {
        most.extend_from_slice(row);
        return;
    }
    let window = 2 * reach + 1;
    let length = (row.len() + 2 * reach).div_ceil(window) * window;
    blocks.clear();
    blocks.resize(3 * length, 0);
    let (padded, from) = blocks.split_at_mut(length);
    padded[reach..reach + row.len()].copy_from_slice(row);
    let (from_start, to_end) = from.split_at_mut(length);
    let starts = from_start.chunks_exact_mut(window);
    let ends = to_end.chunks_exact_mut(window);
    for ((block, starts), ends) in padded.chunks_exact(window).zip(starts).zip(ends) {
        let mut most = 0;
        for (&pixel, start) in block.iter().zip(starts) {
            most = most.max(pixel);
            *start = most;
        }
        let mut most = 0;
        for (&pixel, end) in block.iter().zip(ends).rev() {
            most = most.max(pixel);
            *end = most;
        }
    }
    let ends = to_end[..row.len()].iter();
    most.extend(
        ends.zip(&from_start[2 * reach..])
            .map(|(&end, &start)| end.max(start)),
    );
}

/// A shape drawn apart: over `rect` of a target's pixels (left, top,
/// right and bottom), how much each is covered, the most of what's drawn
/// over it, in the byte above which of `colors` covers it most, so the
/// most covered is the greatest.
#[derive(Default)]
struct Layer {
    target: (usize, usize),
    rect: [usize; 4],
    pixels: Vec<u16>,
    colors: Vec<[f32; 3]>,
}

impl Layer {
    /// Cleared over `rect` of a target `target` pixels across and down.
    fn clear(&mut self, target: (usize, usize), rect: [usize; 4]) {
        self.target = target;
        self.rect = rect;
        self.pixels.clear();
        self.pixels.resize(self.width() * (rect[3] - rect[1]), 0);
        self.colors.clear();
    }

    fn width(&self) -> usize {
        self.rect[2] - self.rect[0]
    }
}

impl Target for Layer {
    fn size(&self) -> (usize, usize) {
        self.target
    }

    /// As it is: its target's signal is taken as it's laid.
    fn signal(&self, srgb: [f32; 3]) -> [f32; 3] {
        srgb
    }

    fn blend(&mut self, x: usize, y: usize, signal: [f32; 3], alpha: f32) {
        let [left, top, right, bottom] = self.rect;
        if !(left..right).contains(&x) || !(top..bottom).contains(&y) {
            return;
        }
        let color = match self.colors.iter().position(|&color| color == signal) {
            Some(color) => color,
            None if self.colors.len() <= usize::from(u8::MAX) => {
                self.colors.push(signal);
                self.colors.len() - 1
            }
            None => return,
        };
        let pixel = &mut self.pixels[(y - top) * (right - left) + x - left];
        *pixel = (*pixel).max(packed(alpha, color));
    }
}

/// How much of a pixel `pixel`, packed, covers.
fn covered(pixel: u16) -> f32 {
    f32::from(pixel >> 8) / f32::from(u8::MAX)
}

/// `alpha` of the `color`th color, packed: as finely as a glyph's raster.
fn packed(alpha: f32, color: usize) -> u16 {
    let alpha = (alpha.clamp(0.0, 1.0) * f32::from(u8::MAX)).round() as u16;
    alpha << 8 | color as u16
}

/// `pixel`, packed, `part` as covered.
fn scaled(pixel: u16, part: f32) -> u16 {
    packed(covered(pixel) * part, usize::from(pixel & 0xff))
}

/// A target drawn into only where a pixel's center is within `rect`
/// (left, top, right and bottom, in its pixels), or (`inverse`) only
/// where it's outside.
struct Clipped<'a> {
    target: &'a mut dyn Target,
    rect: [f32; 4],
    inverse: bool,
}

impl Target for Clipped<'_> {
    fn size(&self) -> (usize, usize) {
        self.target.size()
    }

    fn signal(&self, srgb: [f32; 3]) -> [f32; 3] {
        self.target.signal(srgb)
    }

    fn blend(&mut self, x: usize, y: usize, signal: [f32; 3], alpha: f32) {
        let [left, top, right, bottom] = self.rect;
        let (x_center, y_center) = (x as f32 + 0.5, y as f32 + 0.5);
        let within = (left..right).contains(&x_center) && (top..bottom).contains(&y_center);
        if within != self.inverse {
            self.target.blend(x, y, signal, alpha);
        }
    }
}

/// A target drawn into as much as the shape `edges` outline (in its
/// pixels) covers each pixel, as libass fills it, or (`inverse`) as much as
/// it doesn't; nothing beyond `bounds`, their left, top, right and bottom.
struct Shaped<'a> {
    target: &'a mut dyn Target,
    edges: Vec<Edge>,
    bounds: [f32; 4],
    inverse: bool,
}

impl<'a> Shaped<'a> {
    fn new(target: &'a mut dyn Target, edges: Vec<Edge>, inverse: bool) -> Self {
        let mut bounds = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for [x, y] in edges.iter().flatten() {
            bounds = [
                bounds[0].min(*x),
                bounds[1].min(*y),
                bounds[2].max(*x),
                bounds[3].max(*y),
            ];
        }
        Self {
            target,
            edges,
            bounds,
            inverse,
        }
    }
}

impl Target for Shaped<'_> {
    fn size(&self) -> (usize, usize) {
        self.target.size()
    }

    fn signal(&self, srgb: [f32; 3]) -> [f32; 3] {
        self.target.signal(srgb)
    }

    fn blend(&mut self, x: usize, y: usize, signal: [f32; 3], alpha: f32) {
        let [left, top, right, bottom] = self.bounds;
        let (x, y) = (x as f32, y as f32);
        let near = x + 1.0 > left && x < right && y + 1.0 > top && y < bottom;
        let covered = if near {
            coverage(&self.edges, x, y)
        } else {
            0.0
        };
        let shown = if self.inverse { 1.0 - covered } else { covered };
        // Not where so little is shown it rounds away.
        let alpha = alpha * shown;
        if alpha > 0.0 {
            self.target.blend(x as usize, y as usize, signal, alpha);
        }
    }
}

/// A rounded box, given at `1 / scale` of the target's size.
pub fn fill_rounded(
    target: &mut (impl Target + ?Sized),
    bounds: Bounds<Pixels>,
    radius: f32,
    color: Hsla,
    scale: f32,
) {
    let Rgba { r, g, b, a } = color.into();
    let signal = target.signal([r, g, b]);
    let (target_width, target_height) = target.size();
    let (left, top) = (
        f32::from(bounds.left()) * scale,
        f32::from(bounds.top()) * scale,
    );
    let (width, height) = (
        f32::from(bounds.size.width) * scale,
        f32::from(bounds.size.height) * scale,
    );
    let (half_width, half_height) = (width / 2.0, height / 2.0);
    let radius = (radius * scale).min(half_width).min(half_height);
    let (center_x, center_y) = (left + half_width, top + half_height);
    let columns = span(left, width, target_width);
    for y in span(top, height, target_height) {
        for x in columns.clone() {
            // How far the pixel's center is outside the box's edge.
            let qx = (x as f32 + 0.5 - center_x).abs() - (half_width - radius);
            let qy = (y as f32 + 0.5 - center_y).abs() - (half_height - radius);
            let outside = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
            let coverage = (0.5 - outside).clamp(0.0, 1.0);
            target.blend(x, y, signal, a * coverage);
        }
    }
}

/// Draw `glyph` from its `raster`, its top left pixel at `origin`, an
/// emoji in its own colors or (`silhouette`) by its outline in the
/// glyph's.
fn draw_glyph(
    target: &mut (impl Target + ?Sized),
    (left, top): (i32, i32),
    raster: &GlyphRaster,
    glyph: &LineGlyph,
    silhouette: bool,
) {
    let (width, height) = (raster.size.width.0 as usize, raster.size.height.0 as usize);
    let (target_width, target_height) = target.size();
    let Rgba { r, g, b, a } = glyph.color.into();
    let color = target.signal([r, g, b]);
    let bytes_per_pixel = if glyph.is_emoji { 4 } else { 1 };
    if raster.bytes.len() < width * height * bytes_per_pixel {
        return;
    }
    for row in 0..height {
        let Some(y) = offset(top, row, target_height) else {
            continue;
        };
        for column in 0..width {
            let Some(x) = offset(left, column, target_width) else {
                continue;
            };
            let i = (row * width + column) * bytes_per_pixel;
            if glyph.is_emoji && !silhouette {
                let [blue, green, red, alpha] =
                    [0, 1, 2, 3].map(|c| f32::from(raster.bytes[i + c]) / 255.0);
                let signal = target.signal([red, green, blue]);
                target.blend(x, y, signal, alpha);
            } else {
                // An emoji's outline is its alpha, after its blue, green
                // and red.
                let coverage = f32::from(raster.bytes[i + bytes_per_pixel - 1]) / 255.0;
                target.blend(x, y, color, a * coverage);
            }
        }
    }
}

/// The pixels from `start` for `length` that are on a side of `limit`
/// pixels; none when it's past them.
fn span(start: f32, length: f32, limit: usize) -> std::ops::Range<usize> {
    let first = start.floor().max(0.0) as usize;
    let end = ((start + length).ceil().max(0.0) as usize).min(limit);
    first..end
}

/// `origin + step`, if it is on a side of `limit` pixels.
fn offset(origin: i32, step: usize, limit: usize) -> Option<usize> {
    let at = i64::from(origin) + step as i64;
    usize::try_from(at).ok().filter(|&at| at < limit)
}

/// A picture `width` x `height` read at a point between pixels, `pixel`
/// giving each pixel; the edges extend outwards.
pub fn bilinear<const N: usize>(
    x: f32,
    y: f32,
    width: usize,
    height: usize,
    pixel: impl Fn(usize, usize) -> [f32; N],
) -> [f32; N] {
    let x = x.clamp(0.0, (width - 1) as f32);
    let y = y.clamp(0.0, (height - 1) as f32);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(width - 1), (y0 + 1).min(height - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let [a, b, c, d] = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(x, y)| pixel(x, y));
    std::array::from_fn(|i| {
        let top = a[i] + (b[i] - a[i]) * fx;
        let bottom = c[i] + (d[i] - c[i]) * fx;
        top + (bottom - top) * fy
    })
}

/// A glyph at a size, and where it falls within a pixel, in quarters.
type GlyphKey = (FontId, GlyphId, u32, bool, u8, u8);

/// A glyph's raster, and its offset from the pixel its origin is in.
type Offset = (i32, i32, GlyphRaster);

/// Glyphs rasterized so far: outlines draw each one many times over, from
/// the one raster.
#[derive(Default)]
struct GlyphCache {
    rasters: HashMap<GlyphKey, Option<Offset>>,
}

impl GlyphCache {
    /// `glyph`'s raster at `scale`, and where its top left pixel goes.
    fn get(
        &mut self,
        glyph: &LineGlyph,
        scale: f32,
        text_system: &TextSystem,
    ) -> Option<((i32, i32), &GlyphRaster)> {
        let (x, y) = (
            f32::from(glyph.origin.x) * scale,
            f32::from(glyph.origin.y) * scale,
        );
        let quarter = |v: f32| (v.fract().abs() * 4.0).floor() as u8;
        let key = (
            glyph.font_id,
            glyph.glyph_id,
            f32::from(glyph.font_size).to_bits(),
            glyph.is_emoji,
            quarter(x),
            quarter(y),
        );
        let (floor_x, floor_y) = (x.floor() as i32, y.floor() as i32);
        let cached = self.rasters.entry(key).or_insert_with(|| {
            text_system
                .rasterize_line_glyph(glyph, scale)
                .inspect_err(|err| log::debug!("can't rasterize a subtitle glyph: {err:#}"))
                .ok()
                .flatten()
                .map(|raster| {
                    (
                        raster.origin.x.0 - floor_x,
                        raster.origin.y.0 - floor_y,
                        raster,
                    )
                })
        });
        let (dx, dy, raster) = cached.as_ref()?;
        Some(((floor_x + dx, floor_y + dy), raster))
    }
}

#[cfg(test)]
#[path = "tests/raster.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/raster_properties.rs"]
mod properties;
