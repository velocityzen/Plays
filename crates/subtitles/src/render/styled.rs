//! Lines of an ASS or SSA track laid out as its script has them: in its
//! fonts, sizes and colors, at their alignments within their margins or
//! where `\pos` puts them, with outlines, shadows or boxes as wide as it
//! says, all at the size the picture shows the script's canvas at, outlines
//! and shadows across and down in the units its header says. Lines
//! placed by their alignment stack, the first nearest its edge, and go in
//! the part of the picture that shows; those placed by `\pos` go where it
//! says on the picture, wherever it is. Each run of a line's letters is
//! in its own font and size, as libass sizes them, on its row's baseline,
//! and its drawings are glyphs of it too, its rows as tall as what's in
//! them goes. Its letters are
//! stretched one way about their origins, and each run of a look turned
//! and slanted through a projection of its own, as libass turns them,
//! about `\org` or its alignment's point. A clipped line shows only
//! within its rectangle or drawing on the picture, or only outside it, as
//! much as the drawing covers each pixel. Lines wrap at spaces as their
//! scripts say, into rows as even as they go or as full. They're drawn by
//! layer, then in the order they're in their track, and on one layer those
//! placed by their alignments are moved out of each other's way where
//! they'd overlap, as libass moves them, and keep their places while they
//! show.

mod boxes;
mod karaoke;
mod place;
mod project;
mod shape;
mod wrap;

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    Blur, Bounds, Font, FontId, Pixels, SharedString, TextAlign, WindowTextSystem, WrappedLine, px,
};

use self::boxes::{back, background, box_marks, copies, drawn_mark, shapes};
use self::karaoke::{sweeps, swept_in};
use self::place::{Run, parts, place_lines, placed, rule_bounds};
use self::project::{Piece, drawings_layer, layer, pieces};
use self::shape::shape;
use crate::ass::Edge;
use crate::cue::{BorderStyle, Drawn, Look, Singing, Styled, Text, Turn};
use crate::render::layout::{TextMark, TextPlace};
use crate::ycbcr::YCbCr;

/// How a span looks when its script doesn't say: as libass's own style.
const PLAIN: Look = Look {
    fill: 0xffff_ffff,
    secondary: 0x00ff_ffff,
    outline: 0x0000_00ff,
    shadow: 0x0000_007f,
    underline: false,
    strikeout: false,
    karaoke: None,
    outline_width: [2.0; 2],
    shadow_offset: [3.0; 2],
    spacing: 0.0,
    turn: Turn::NONE,
    blur: 0.0,
    be: 0,
    size: 0.0,
};

/// Where a line's underlines and strikethroughs go, in pixels: how far
/// below its baseline the underline's middle is, how far above it the
/// strikethrough's, and how thick they are.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rules {
    pub underline: f32,
    pub strikeout: f32,
    pub thickness: f32,
}

impl Rules {
    /// As `font`'s underline is at `font_size`, a pixel thick at least, and
    /// strikethroughs halfway up its x-height.
    pub(crate) fn of(text_system: &WindowTextSystem, font: FontId, font_size: Pixels) -> Self {
        Self::unit(text_system, font).at(f32::from(font_size))
    }

    /// As `font`'s are at a size of 1, however thin.
    fn unit(text_system: &WindowTextSystem, font: FontId) -> Self {
        let one = px(1.0);
        Self {
            underline: -f32::from(text_system.underline_position(font, one)),
            strikeout: f32::from(text_system.x_height(font, one)) / 2.0,
            thickness: f32::from(text_system.underline_thickness(font, one)),
        }
    }

    /// These, a font's at a size of 1, at `font_size`, a pixel thick at
    /// least.
    fn at(self, font_size: f32) -> Self {
        Self {
            underline: self.underline * font_size,
            strikeout: self.strikeout * font_size,
            thickness: (self.thickness * font_size).max(1.0),
        }
    }
}

/// A font a line's letters are in, as libass sizes it: its font, its
/// ascent, descent, win ascent and win descent, and where its underlines
/// and strikethroughs go, at a size of 1.
struct Face {
    font: Font,
    metrics: [f32; 4],
    rules: Rules,
}

impl Face {
    fn of(font: Font, text_system: &WindowTextSystem) -> Self {
        let font_id = text_system.resolve_font(&font);
        Self {
            metrics: metrics(text_system, font_id),
            rules: Rules::unit(text_system, font_id),
            font,
        }
    }

    /// How tall its letters are at a size of 1: its win ascent and
    /// descent, as libass sizes fonts, half a size at least.
    fn cell(&self) -> f32 {
        let [_, _, win_ascent, win_descent] = self.metrics;
        (win_ascent + win_descent).max(0.5)
    }

    /// How far below where gpui puts the baseline of a row of its letters
    /// at `font_size` libass puts it: as far from the row's middle as its
    /// ascent and descent say, and its win ascent down.
    fn lowered(&self, font_size: f32) -> f32 {
        let [ascent, descent, win_ascent, win_descent] = self.metrics;
        font_size * ((win_ascent - win_descent) - (ascent - descent)) / 2.0
    }
}

/// A font's ascent, descent, win ascent and win descent, each at a size
/// of 1; its ascent and descent again where it has no win metrics.
fn metrics(text_system: &WindowTextSystem, font_id: FontId) -> [f32; 4] {
    let ascent = f32::from(text_system.ascent(font_id, px(1.)));
    let descent = f32::from(text_system.descent(font_id, px(1.))).abs();
    let [win_ascent, win_descent] = text_system
        .win_metrics(font_id)
        .unwrap_or([ascent, descent]);
    [ascent, descent, win_ascent, win_descent]
}

/// How a span of a line is sized: which of the line's faces it's in, and
/// how many times as tall as the line's its letters are.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sizing {
    face: usize,
    scale: f32,
}

impl Sizing {
    /// As its line is.
    const LINE: Self = Self {
        face: 0,
        scale: 1.0,
    };
}

/// The face of `faces` letters sized as `sizing` are in, and their font
/// size, in a line whose letters are `line_height` pixels tall.
fn sized(faces: &[Face], sizing: Sizing, line_height: f32) -> (&Face, f32) {
    let face = faces.get(sizing.face).unwrap_or(&faces[0]);
    (face, line_height * sizing.scale / face.cell())
}

/// A line shaped and sized for painting, and where it goes.
struct Line<'a> {
    text: &'a Text,
    styled: &'a Styled,
    /// Its rows: in their fill colors, and in their outline and shadow
    /// colors if it has outlines and shadows drawn as text.
    fills: Vec<Rc<WrappedLine>>,
    outlines: Vec<Rc<WrappedLine>>,
    shadows: Vec<Rc<WrappedLine>>,
    /// Its rows in their fills, for karaoke sweeps part way through.
    sung: Vec<Rc<WrappedLine>>,
    /// Its rows in what they cut out of its outline drawn as one shape
    /// (`cut_of`), if any of them cut it out.
    cuts: Vec<Rc<WrappedLine>>,
    /// Where in `text` each row starts, in bytes.
    starts: Vec<usize>,
    /// How wide each glyph of each row is on its own, where its letters
    /// are set apart (none where they aren't): from where it starts to
    /// where the next would but for its spacing.
    glyph_widths: Vec<Vec<f32>>,
    /// How far on from where it starts each glyph of each row's ink is,
    /// where a karaoke sweep is part way through (none where none is).
    inks: Vec<Vec<Option<f32>>>,
    /// How far below each row's top its text's is, and how tall it is: as
    /// its letters' sizes and its drawings need, else a line.
    heights: Vec<(f32, f32)>,
    /// The faces its letters are in, its own first, and how each of its
    /// text's spans is sized.
    faces: Vec<Face>,
    sizings: Vec<Sizing>,
    /// Its drawings, as big as they're drawn.
    drawings: Vec<Sized<'a>>,
    /// How many pixels a unit of the script is, across and down.
    scale: (f32, f32),
    font_size: f32,
    line_height: f32,
    /// How far its baseline is below the top of a row of its text: its
    /// font's win ascent.
    ascent: f32,
    /// How far below where gpui puts a row's baseline its font's win
    /// ascent puts it, in pixels.
    lowered: f32,
    /// The encoding its script's colors were chosen for and its video's,
    /// if it has both: its colors are carried from one to the other.
    ycbcr: Option<(YCbCr, YCbCr)>,
    wrap_width: f32,
    height: f32,
    /// How far its outlines go beside, above and below its text, in pixels,
    /// as lines are kept apart by.
    around: [f32; 3],
    /// How many pixels a unit of its outlines and shadows is, across and
    /// down.
    borders: (f32, f32),
    /// And of its blurs.
    blurs: (f32, f32),
    /// How far across its text goes from the left of where it wraps.
    extent: (f32, f32),
    /// The left of where it wraps, and its top.
    origin: (f32, f32),
    /// Where on the picture it's turned about, if its script says.
    about: Option<(f32, f32)>,
    /// Where it was when last laid out, if it stays there.
    kept: Option<Area>,
    /// Where it shows, or (if inverse) doesn't.
    clip: Option<(Bounds<Pixels>, bool)>,
    /// The edges of the drawing it shows within on the picture, or (if
    /// inverse) outside.
    shape_clip: Option<(Arc<[Edge]>, bool)>,
}

/// A drawing in a line, as big as it's drawn: how many pixels its units
/// are across and down, how wide it is, and how far above and below the
/// baseline it goes, as libass sizes it.
struct Sized<'a> {
    drawn: &'a Drawn,
    scale: (f32, f32),
    advance: f32,
    above: f32,
    below: f32,
}

impl<'a> Sized<'a> {
    /// `drawn`, its units `scale` pixels across and down: as wide as its
    /// points go across, as tall as they go down, lowered as it is.
    fn new(drawn: &'a Drawn, scale: (f32, f32)) -> Self {
        let [left, top, right, bottom] = drawn.drawing.bounds().unwrap_or_default();
        let (across, down) = scale;
        Self {
            drawn,
            scale,
            advance: (right - left) * across,
            above: (bottom - top - drawn.lowered) * down,
            below: drawn.lowered * down,
        }
    }
}

/// Where the lines that collide went when they were last laid out, by
/// their ReadOrders, so each keeps its place while it shows, as libass
/// keeps them. It's for one place: laid out anywhere else, they start
/// afresh.
#[derive(Debug, Default)]
pub struct Places {
    /// Each one's ReadOrder, how tall it was and where it went.
    now: Vec<(i32, f32, Area)>,
    /// The time before's, kept for its room.
    before: Vec<(i32, f32, Area)>,
}

/// Where a line is, its edges.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    top: f32,
    bottom: f32,
    left: f32,
    right: f32,
}

impl Area {
    /// It and `other` overlap, down and across.
    fn overlaps(self, other: Self) -> bool {
        self.top < other.bottom
            && other.top < self.bottom
            && self.left < other.right
            && other.left < self.right
    }
}

/// Lay out `texts`, sized `size` times as their scripts say, those
/// `script_sized` as they say, in their own fonts or else `family`, those
/// that collide where `places` had them if they still can be.
pub(crate) fn styled_marks(
    texts: &[&Text],
    size: f32,
    family: &SharedString,
    place: &TextPlace,
    places: &mut Places,
    text_system: &WindowTextSystem,
) -> Vec<TextMark> {
    let mut lines: Vec<Line> = texts
        .iter()
        .filter_map(|text| {
            // Grown or shrunk, a placed line wouldn't fit where its script
            // measured it to.
            let sized = text
                .styled
                .as_ref()
                .is_some_and(|styled| styled.script_sized);
            shape(
                text,
                if sized { 1.0 } else { size },
                family,
                place,
                text_system,
            )
        })
        .collect();
    place_lines(&mut lines, place, places);
    lines
        .iter()
        .flat_map(|line| marks(line, place.as_shapes))
        .collect()
}

/// Picks a color of a look, for a span's first row or (if not) another.
type Color = fn(&Look, bool) -> u32;

/// What a span's letters are filled with: its secondary color part way
/// through its karaoke syllable, but where its first row's are sung.
fn fill_of(look: &Look, first: bool) -> u32 {
    match look.singing() {
        Some(singing) if !first || singing.part < 1.0 => look.secondary,
        _ => look.fill,
    }
}

/// How a span's letters are outlined: not at all part way through a `\ko`
/// syllable, but in its first row.
fn outline_of(look: &Look, first: bool) -> u32 {
    match look.singing() {
        Some(singing) if !first && !singing.outlined => look.outline & 0xffff_ff00,
        _ => look.outline,
    }
}

/// What a span's letters cut out of its outline drawn as one shape: all of
/// it under them where they're filled with a color that isn't opaque, as
/// libass cuts it, in that color made opaque; else none of it, in that
/// color made clear.
fn cut_of(look: &Look, first: bool) -> u32 {
    let fill = fill_of(look, first);
    if fill & 0xff < 0xff {
        fill | 0xff
    } else {
        fill & 0xffff_ff00
    }
}

/// Part of a row of it is sung, and part not.
fn swept(singing: Singing) -> bool {
    singing.part > 0.0 && singing.part < 1.0
}

/// Which of a numeric keypad's rows a line's alignment is in: 0 at the
/// bottom.
fn row(line: &Line) -> u8 {
    (line.styled.alignment.clamp(1, 9) - 1) / 3
}

impl Line<'_> {
    /// How wide the outline of what looks as `look` does is, across and
    /// down, in pixels.
    fn outline(&self, look: &Look) -> [f32; 2] {
        let [across, down] = look.outline_width;
        [across * self.borders.0, down * self.borders.1]
    }

    /// How far off its shadow is.
    fn shadow(&self, look: &Look) -> [f32; 2] {
        let [across, down] = look.shadow_offset;
        [across * self.borders.0, down * self.borders.1]
    }

    /// Whether any of its spans is sized other than as it is.
    fn is_sized(&self) -> bool {
        self.sizings.iter().any(|&sizing| sizing != Sizing::LINE)
    }

    /// The face letters sized as `sizing` are in, and their font size.
    fn sized(&self, sizing: Sizing) -> (&Face, f32) {
        sized(&self.faces, sizing, self.line_height)
    }

    /// How a row of letters sized as `sizing` is laid out for gpui to draw
    /// on its row's baseline: their font size, ascent and descent, and how
    /// far below where gpui puts its baseline it's lowered.
    fn drawn_as(&self, sizing: Sizing) -> ([Pixels; 3], f32) {
        let (face, font_size) = self.sized(sizing);
        let [ascent, descent, ..] = face.metrics.map(|metric| metric * font_size);
        let lowered = self.ascent - (self.line_height - ascent - descent) / 2.0 - ascent;
        ([px(font_size), px(ascent), px(descent)], lowered)
    }

    /// How far from the left of where it wraps its alignment's point on
    /// its text is, across: what `\pos` places, and what it's turned
    /// about.
    fn anchor(&self) -> f32 {
        let (left, right) = self.extent;
        match align(self.styled.alignment) {
            TextAlign::Left => left,
            TextAlign::Center => (left + right) / 2.0,
            TextAlign::Right => right,
        }
    }

    /// Where its text is.
    fn area(&self) -> Area {
        let (x, y) = self.origin;
        Area {
            top: y,
            bottom: y + self.height,
            left: x + self.extent.0,
            right: x + self.extent.1,
        }
    }

    /// Where its text is with the outlines around it, as libass keeps lines
    /// apart.
    fn outlined_area(&self) -> Area {
        let Area {
            top,
            bottom,
            left,
            right,
        } = self.area();
        let [beside, above, below] = self.around;
        Area {
            top: top - above,
            bottom: bottom + below,
            left: left - beside,
            right: right + beside,
        }
    }
}

/// How rows line up across where they wrap, as a numeric keypad's columns.
fn align(alignment: u8) -> TextAlign {
    match alignment % 3 {
        1 => TextAlign::Left,
        2 => TextAlign::Center,
        _ => TextAlign::Right,
    }
}

/// What a line draws, back to front: its shadow, its outline or boxes, its
/// text, and its underlines and strikethroughs, which are outlined and
/// shadowed with it; or for BorderStyle 4, a box behind it all; clipped to
/// its rectangle and drawing, if it is. Its shadow and outline are each
/// one shape `as_shapes`, else copies of its text. Each run of a line
/// any of which is turned, slanted, stretched or blurred is drawn on its
/// own, as libass draws it, through its projection, each layer of all of
/// them before the next; a blurred one's shadow and outline blurred, and
/// its fill too if it has no outline or it's BorderStyle 3.
fn marks(line: &Line, as_shapes: bool) -> Vec<TextMark> {
    let parts = parts(line, align(line.styled.alignment));
    let placed = placed(line, &parts);
    let pieces = pieces(line, &parts);
    let fill = |bounds, color| background(line, bounds, color);
    // Each part's underlines and strikethroughs, and the runs they're of.
    let ruled: Vec<(Bounds<Pixels>, Run)> = line
        .fills
        .iter()
        .enumerate()
        .zip(&parts)
        .flat_map(|((index, wrapped), part)| rule_bounds((index, wrapped), part, line))
        .collect();
    let mut marks = Vec::new();
    if line.styled.border_style == BorderStyle::Back {
        marks.extend(back(line).map(|(bounds, color)| fill(bounds, color)));
    }
    // Its shadow, outline, fill and sweeps, of each of `pieces`.
    let layers = |pieces: &[Piece]| -> [Vec<TextMark>; 4] {
        let [shadows, outlines] = if line.styled.border_style == BorderStyle::Box {
            box_marks(line, &parts, pieces, as_shapes)
        } else if as_shapes {
            shapes(line, pieces, &ruled, &placed)
        } else {
            copies(line, pieces, &ruled, &placed)
        };
        let mut fills = Vec::new();
        // Where none of it is swept: that's drawn in its place.
        let unsung = |piece: &Piece, marks| {
            let swept = swept_in(line, &parts, piece, (&ruled, &placed));
            swept.into_iter().fold(marks, |marks, (_, bounds)| {
                vec![TextMark::Clipped {
                    bounds,
                    inverse: true,
                    marks,
                }]
            })
        };
        layer(pieces, false, &mut fills, |piece, marks| {
            marks.extend(unsung(
                piece,
                vec![piece.row(line, &piece.rows.fill, (0.0, 0.0))],
            ));
        });
        drawings_layer(
            line,
            (pieces, &placed),
            false,
            &mut fills,
            |piece, drawn| {
                let color = fill_of(&drawn.look, drawn.first);
                unsung(piece, vec![drawn_mark(line, drawn, (0.0, 0.0), color)])
            },
        );
        layer(pieces, false, &mut fills, |piece, marks| {
            let rules: Vec<TextMark> = piece
                .ruled(&ruled)
                .map(|&(bounds, run)| fill(bounds, fill_of(&run.look, run.first)))
                .collect();
            if !rules.is_empty() {
                marks.extend(unsung(piece, rules));
            }
        });
        let sweeps = sweeps(line, &parts, pieces, (&ruled, &placed));
        [shadows, outlines, fills, sweeps]
    };
    let blurs: Vec<Option<Blur>> = pieces
        .iter()
        .map(|piece| piece.runs.first().and_then(|run| blur_of(line, &run.look)))
        .collect();
    if blurs.iter().all(Option::is_none) {
        marks.extend(layers(&pieces).into_iter().flatten());
    } else {
        // Each piece's layers blurred on their own, as libass blurs each
        // run: its outline and shadow, and its fill and sweeps if it has
        // no outline or it's BorderStyle 3, within what clips them.
        let mut each: Vec<_> = pieces
            .iter()
            .zip(&blurs)
            .map(|(piece, blur)| {
                let filled = piece.runs.iter().any(|run| {
                    line.styled.border_style == BorderStyle::Box
                        || run.look.outline_width == [0.0; 2]
                });
                (layers(std::slice::from_ref(piece)), *blur, filled)
            })
            .collect();
        for at in 0..4 {
            for (layers, blur, filled) in &mut each {
                let layer = std::mem::take(&mut layers[at]);
                match blur.filter(|_| at < 2 || *filled) {
                    Some(blur) if !layer.is_empty() => {
                        marks.extend(blurred_within_clips(blur, layer));
                    }
                    _ => marks.extend(layer),
                }
            }
        }
    }
    clipped(line, marks)
}

/// `marks`, those of `line`, within its clip and its shape's, if it has
/// them.
fn clipped(line: &Line, marks: Vec<TextMark>) -> Vec<TextMark> {
    let marks = match line.clip {
        Some((bounds, inverse)) => vec![TextMark::Clipped {
            bounds,
            inverse,
            marks,
        }],
        None => marks,
    };
    match &line.shape_clip {
        Some((edges, inverse)) => vec![TextMark::Shaped {
            edges: Arc::clone(edges),
            inverse: *inverse,
            marks,
        }],
        None => marks,
    }
}

/// `marks` blurred as `blur` says, within what clips them, where that is a
/// whole one of them: a karaoke sweep's edge, as libass sweeps the bitmap
/// it's blurred.
fn blurred_within_clips(blur: Blur, marks: Vec<TextMark>) -> Vec<TextMark> {
    let mut blurred = Vec::new();
    let mut unclipped = Vec::new();
    for mark in marks {
        match mark {
            TextMark::Clipped {
                bounds,
                inverse,
                marks,
            } => {
                if !unclipped.is_empty() {
                    blurred.push(TextMark::Blurred {
                        blur,
                        marks: std::mem::take(&mut unclipped),
                    });
                }
                blurred.push(TextMark::Clipped {
                    bounds,
                    inverse,
                    marks: vec![TextMark::Blurred { blur, marks }],
                });
            }
            mark => unclipped.push(mark),
        }
    }
    if !unclipped.is_empty() {
        blurred.push(TextMark::Blurred {
            blur,
            marks: unclipped,
        });
    }
    blurred
}

/// How much of a `\blur` a Gaussian's standard deviation is, as libass
/// has it: 2 / √(ln 256).
const BLUR_DEVIATION: f32 = 0.849_321_8;

/// How a run in `line` that looks as `look` does is blurred: its
/// Gaussian's standard deviation in pixels, none where libass skips it;
/// none if it isn't at all.
fn blur_of(line: &Line, look: &Look) -> Option<Blur> {
    let (across, down) = line.blurs;
    let sigma = [across, down].map(|scale| look.blur * scale * BLUR_DEVIATION);
    // libass blurs only if its variance either way is more than this.
    let sigma = if sigma.iter().any(|sigma| sigma * sigma > 0.001) {
        sigma
    } else {
        [0.0; 2]
    };
    (sigma != [0.0; 2] || look.be > 0).then_some(Blur {
        sigma,
        passes: look.be,
    })
}

/// `color`, chosen for a picture in the first encoding of `ycbcr`, as it
/// shows on one in the second; as it is without them.
fn carried(ycbcr: Option<(YCbCr, YCbCr)>, color: u32) -> u32 {
    ycbcr.map_or(color, |(script, video)| script.carried(video, color))
}

#[cfg(test)]
#[path = "tests/styled.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/styled_properties.rs"]
mod properties;
