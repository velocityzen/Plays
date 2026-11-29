//! Lines of an ASS or SSA track laid out as its script has them: in its
//! fonts, sizes and colors, at their alignments within their margins or
//! where `\pos` puts them, with outlines, shadows or boxes as wide as it
//! says, all at the size the picture shows the script's canvas at, outlines
//! and shadows across and down in the units its header says. Lines
//! placed by their alignment stack, the first nearest its edge, and go in
//! the part of the picture that shows; those placed by `\pos` go where it
//! says on the picture, wherever it is. A line's drawings are glyphs of
//! it, as libass sizes them, its rows as tall as they go. A clipped line
//! shows only within its rectangle or drawing on the picture, or only
//! outside it, as much as the drawing covers each pixel. Lines wrap at
//! spaces as their scripts say, into rows as even as they go or as full.
//! They're drawn by layer, then in the order they're in their track, and
//! on one layer those placed by their alignments are moved out of each
//! other's way where they'd overlap, as libass moves them, and keep their
//! places while they show.

use std::borrow::Cow;
use std::f32::consts::TAU;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use gpui::{
    Bounds, Font, FontFeatures, FontId, FontStyle, FontWeight, LineLayout, Pixels, ShapedGlyph,
    ShapedRun, SharedString, TextAlign, TextRun, Window, WindowTextSystem, WrappedLine,
    WrappedLineLayout, point, px, rgba, size,
};

use crate::ass::Edge;
use crate::cue::{
    BorderStyle, DRAWN, Drawn, Look, ScrollDirection, Singing, Span, Styled, Text, Wrap,
};
use crate::render::layout::{TextMark, TextPlace, row_widths};
use crate::render::theme::{ABOVE_CONTROLS, MIN_WRAP, OUTLINE_RING, OUTLINE_RINGS};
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
};

/// A font's features, as libass shapes letters: kerned or not, then, for
/// letters spaced apart, without ligatures.
static FEATURES: LazyLock<[[FontFeatures; 2]; 2]> = LazyLock::new(|| {
    let off = |tags: &[&str]| {
        FontFeatures(Arc::new(
            tags.iter().map(|&tag| (tag.to_owned(), 0)).collect(),
        ))
    };
    [
        [off(&["kern"]), off(&["kern", "liga", "clig"])],
        [off(&[]), off(&["liga", "clig"])],
    ]
});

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
        Self {
            underline: -f32::from(text_system.underline_position(font, font_size)),
            strikeout: f32::from(text_system.x_height(font, font_size)) / 2.0,
            thickness: f32::from(text_system.underline_thickness(font, font_size)).max(1.0),
        }
    }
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
    /// Where in `text` each row starts, in bytes.
    starts: Vec<usize>,
    /// How far below each row's top its text's is, and how tall it is: as
    /// its drawings need, else a line.
    heights: Vec<(f32, f32)>,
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
    /// How wide its outline is, and how far its shadow is, across and
    /// down, in pixels.
    outline: [f32; 2],
    shadow: [f32; 2],
    /// How many pixels a unit of its outlines and shadows is, across and
    /// down.
    borders: (f32, f32),
    rules: Rules,
    /// How far across its text goes from the left of where it wraps.
    extent: (f32, f32),
    /// The left of where it wraps, and its top.
    origin: (f32, f32),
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

/// Where a line's text is, its edges.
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

/// Lay out `texts`, sized `size` times as their scripts say, in their
/// own fonts or else `family`, those that collide where `places` had
/// them if they still can be.
pub(crate) fn styled_marks(
    texts: &[&Text],
    size: f32,
    family: &SharedString,
    place: &TextPlace,
    places: &mut Places,
    window: &mut Window,
) -> Vec<TextMark> {
    let mut lines: Vec<Line> = texts
        .iter()
        .filter_map(|text| shape(text, size, family, place, window))
        .collect();
    place_lines(&mut lines, place, places);
    lines
        .iter()
        .flat_map(|line| marks(line, place.in_pixels))
        .collect()
}

/// How many pixels a unit of `styled`'s script is, across and down: the
/// decoded picture is its canvas.
fn script_scale(styled: &Styled, place: &TextPlace) -> (f32, f32) {
    per(decoded(place), styled.canvas)
}

/// How many pixels a unit of `styled`'s outlines and shadows is, across
/// and down: the decoded picture is the size its script has them in, else
/// the video's own size, else its canvas.
fn border_scale(styled: &Styled, place: &TextPlace) -> (f32, f32) {
    let units = styled
        .borders
        .or_else(|| place.framing.and_then(|framing| framing.pixels()))
        .unwrap_or(styled.canvas);
    per(decoded(place), units)
}

/// How wide and tall the decoded picture shows, in pixels.
fn decoded(place: &TextPlace) -> (f32, f32) {
    let picture = place.picture;
    place.framing.map_or(
        (
            f32::from(picture.size.width),
            f32::from(picture.size.height),
        ),
        |framing| framing.decoded(picture),
    )
}

/// How many of `pixels` there are to a unit of `units`, across and down.
fn per((width, height): (f32, f32), (across, down): (f32, f32)) -> (f32, f32) {
    (width / across.max(1.0), height / down.max(1.0))
}

/// Where a point of `styled`'s script shows, turned and cropped with the
/// picture.
fn on_picture(styled: &Styled, place: &TextPlace, (x, y): (f32, f32)) -> (f32, f32) {
    let (canvas_width, canvas_height) = styled.canvas;
    let at = [
        x / canvas_width.max(1.0),
        y / canvas_height.max(1.0),
        0.0,
        0.0,
    ];
    let [x, y, ..] = place.framing.map_or(at, |framing| framing.place(at).0);
    let picture = place.picture;
    (
        f32::from(picture.left()) + f32::from(picture.size.width) * x,
        f32::from(picture.top()) + f32::from(picture.size.height) * y,
    )
}

/// The font `styled` names, if it's installed or its track brings it, else
/// `family`.
fn family_of(styled: &Styled, family: &SharedString, window: &Window) -> SharedString {
    add_fonts(styled, window);
    let named = SharedString::from(styled.font.to_string());
    let installed = !named.is_empty()
        && window
            .text_system()
            .font_id(&gpui::font(named.clone()))
            .is_ok();
    if installed { named } else { family.clone() }
}

/// Hands the fonts `styled`'s track brings to the text system, if they
/// aren't yet, one at a time so one that won't load keeps none of the
/// others out.
fn add_fonts(styled: &Styled, window: &Window) {
    let Some(fonts) = &styled.fonts else {
        return;
    };
    for font in fonts.take() {
        if let Err(err) = window.text_system().add_fonts(vec![Cow::Owned(font)]) {
            log::warn!("a subtitle track's font won't load: {err:#}");
        }
    }
}

fn shape<'a>(
    text: &'a Text,
    size: f32,
    family: &SharedString,
    place: &TextPlace,
    window: &mut Window,
) -> Option<Line<'a>> {
    let styled = text.styled.as_ref()?;
    let scale = script_scale(styled, place);
    let (across, down) = scale;
    let family = family_of(styled, family, window);
    // A script's font size is the height of a line: its font's win ascent
    // and descent, as libass sizes it, or its ascent and descent if it has
    // none.
    let font = gpui::font(family);
    let text_system = window.text_system();
    let font_id = text_system.resolve_font(&font);
    let [ascent, descent, win_ascent, win_descent] = metrics(text_system, font_id);
    let cell = win_ascent + win_descent;
    // No taller than the picture, whatever the script says.
    let line_height = (styled.size * down * size).min(f32::from(place.visible.size.height));
    if line_height < 1.0 {
        return None;
    }
    let font_size = line_height / cell.max(0.5);
    // gpui puts a row's baseline as far from its middle as its ascent and
    // descent say, libass its win ascent down.
    let lowered = font_size * ((win_ascent - win_descent) - (ascent - descent)) / 2.0;
    let (drawings, widths) = drawings_of(styled, scale);
    let rules = Rules::of(text_system, font_id, px(font_size));
    let wrap_width = wrap_width(styled, place, across);
    let ycbcr = styled
        .ycbcr
        .zip(place.framing.and_then(|framing| framing.ycbcr()));
    let spacings = spacings(text, across * size);
    // Each part between line breaks, in a row of its own unless it's to
    // wrap, in which case each row is shaped on its own.
    let shape_range = |range: Range<usize>, color: Color, window: &mut Window| {
        let runs = runs(text, range.clone(), (&font, ycbcr), color);
        shape_rows(
            text,
            range,
            (px(font_size), &runs),
            &spacings,
            &widths,
            window,
        )
    };
    let parts = shape_range(0..text.text.len(), fill_of, window);
    let rows = rows_of(&text.text, &parts, wrap_width, styled.wrap);
    let wrapped = rows.len() > parts.len();
    let shaped = |color: Color, window: &mut Window| {
        if wrapped {
            rows.iter()
                .flat_map(|row| shape_range(row.clone(), color, window))
                .collect()
        } else {
            shape_range(0..text.text.len(), color, window)
        }
    };
    let borders = border_scale(styled, place);
    let (x, y) = borders;
    let outline = [styled.outline[0] * x, styled.outline[1] * y];
    let shadow = [styled.shadow[0] * x, styled.shadow[1] * y];
    let border_style = styled.border_style;
    let fills = if wrapped {
        shaped(fill_of, window)
    } else {
        parts
    };
    let shaped_if = |shown: bool, color: Color, window: &mut Window| {
        if shown {
            shaped(color, window)
        } else {
            Vec::new()
        }
    };
    let outlined = outline.iter().any(|&width| width > 0.0) && border_style != BorderStyle::Box;
    let outlines = shaped_if(outlined, outline_of, window);
    let shadowed = shadow != [0.0; 2] && border_style == BorderStyle::Outline;
    let shadows = shaped_if(shadowed, |look, _| look.shadow, window);
    let sung = shaped_if(sweeping(text), |look, _| look.fill, window);
    let starts: Vec<usize> = rows.iter().map(|row| row.start).collect();
    let extent = extent(&fills, wrap_width, align(styled.alignment));
    let lettered = (font_size * win_ascent, font_size * win_descent, line_height);
    let heights = row_heights(&fills, &starts, &drawings, lettered);
    let height = heights.iter().map(|(_, tall)| tall).sum();
    Some(Line {
        text,
        styled,
        fills,
        outlines,
        shadows,
        sung,
        starts,
        heights,
        drawings,
        scale,
        font_size,
        line_height,
        ascent: lettered.0,
        lowered,
        ycbcr,
        wrap_width,
        height,
        outline,
        shadow,
        borders,
        rules,
        extent,
        origin: (0.0, 0.0),
        kept: None,
        clip: clip_on_picture(styled, place),
        shape_clip: shape_on_picture(styled, place),
    })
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

/// `styled`'s drawings, its script's units `scale` pixels across and
/// down, at its letters' scale too, not the size the settings give
/// letters, as libass doesn't scale them with its fonts; and where each
/// is and how wide, for the spaces they're in.
fn drawings_of(styled: &Styled, (across, down): (f32, f32)) -> (Vec<Sized<'_>>, Vec<(usize, f32)>) {
    let scale = (across * styled.scale, down * styled.scale);
    let drawings: Vec<Sized> = styled
        .drawings
        .iter()
        .map(|drawn| Sized::new(drawn, scale))
        .collect();
    let widths = drawings
        .iter()
        .map(|sized| (sized.drawn.at, sized.advance))
        .collect();
    (drawings, widths)
}

/// How far below the top of each row of `fills`, which start in their
/// line's text at `starts`, its letters' top is, and how tall it is, as
/// libass makes a row as tall as its glyphs: as far above the baseline as
/// the highest of its drawings and letters, a letter `ascent`, and below
/// it as the lowest, a letter `descent`; for a row of letters alone, a
/// `line_height`, its letters at its top.
fn row_heights(
    fills: &[Rc<WrappedLine>],
    starts: &[usize],
    drawings: &[Sized],
    (ascent, descent, line_height): (f32, f32, f32),
) -> Vec<(f32, f32)> {
    fills
        .iter()
        .zip(starts)
        .map(|(fill, &start)| {
            let row = start..start + fill.text.len();
            let within = || {
                drawings
                    .iter()
                    .filter(|sized| row.contains(&sized.drawn.at))
            };
            let count = within().count();
            if count == 0 {
                return (0.0, line_height);
            }
            let lettered = fill.text.chars().count() > count;
            let none = if lettered {
                (ascent, descent)
            } else {
                (f32::NEG_INFINITY, f32::NEG_INFINITY)
            };
            let (above, below) = within().fold(none, |(above, below), sized| {
                (above.max(sized.above), below.max(sized.below))
            });
            (above - ascent, above + below)
        })
        .collect()
}

/// The rows of `text` within `range`, between its line breaks, shaped
/// at `font_size` in `runs`, their letters set apart as `spacings` say,
/// and the spaces of its drawings as wide as `widths` say.
fn shape_rows(
    text: &Text,
    range: Range<usize>,
    (font_size, runs): (Pixels, &[TextRun]),
    spacings: &[(usize, f32)],
    widths: &[(usize, f32)],
    window: &mut Window,
) -> Vec<Rc<WrappedLine>> {
    let mut from = range.start;
    let shaped = window.text_system().shape_text(
        text.text[range].to_owned().into(),
        font_size,
        runs,
        None,
        None,
    );
    shaped
        .map(|rows| {
            rows.into_iter()
                .map(|row| {
                    let at = from;
                    from += row.text.len() + 1;
                    let row = if spacings.is_empty() {
                        row
                    } else {
                        spaced_apart(row, at, spacings)
                    };
                    Rc::new(widened(row, at, widths))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// How wide `styled`'s rows go, `across` pixels a unit of its script: its
/// canvas or the picture, but for its margins, a quarter of the picture at
/// least.
fn wrap_width(styled: &Styled, place: &TextPlace, across: f32) -> f32 {
    let visible = f32::from(place.visible.size.width);
    let [left, right, _] = styled.margins;
    match styled.position {
        Some(_) => (styled.canvas.0 - left - right) * across,
        None => visible - (left + right) * across,
    }
    .max(visible * MIN_WRAP)
}

/// How far apart `text`'s letters are, `per_unit` pixels a unit of its
/// script: where each of its spans ends, in bytes, and how far; none if
/// none are apart.
fn spacings(text: &Text, per_unit: f32) -> Vec<(usize, f32)> {
    let spaced = |span: &Span| span.look.map_or(0.0, |look| look.spacing);
    if text.spans.iter().all(|span| spaced(span) == 0.0) {
        return Vec::new();
    }
    let mut end = 0;
    text.spans
        .iter()
        .map(|span| {
            end += span.len;
            (end, spaced(span) * per_unit)
        })
        .collect()
}

/// `line` with its letters spaced apart as libass spaces them: each of its
/// glyphs' clusters as much further on as those before it are spaced from
/// what follows, and the line as much wider as all of them are, the last
/// too. Its text starts `from` bytes into its line's, which `spacings`
/// are of.
fn spaced_apart(mut line: WrappedLine, from: usize, spacings: &[(usize, f32)]) -> WrappedLine {
    let spacing = |at: usize| {
        let span = spacings.partition_point(|&(end, _)| end <= at);
        spacings.get(span).map_or(0.0, |&(_, spacing)| spacing)
    };
    let layout = &line.unwrapped_layout;
    let (mut shift, mut after) = (0.0, 0.0);
    let mut cluster = None;
    let mut runs = Vec::with_capacity(layout.runs.len());
    for run in &layout.runs {
        let mut glyphs = Vec::with_capacity(run.glyphs.len());
        for glyph in &run.glyphs {
            let mark = line.text[glyph.index..]
                .chars()
                .next()
                .is_some_and(combining);
            if cluster != Some(glyph.index) && !mark {
                shift += after;
                after = spacing(from + glyph.index);
            }
            cluster = Some(glyph.index);
            glyphs.push(ShapedGlyph {
                position: point(glyph.position.x + px(shift), glyph.position.y),
                ..glyph.clone()
            });
        }
        runs.push(ShapedRun {
            font_id: run.font_id,
            glyphs,
        });
    }
    let unwrapped = LineLayout {
        font_size: layout.font_size,
        width: (layout.width + px(shift + after)).max(px(0.0)),
        ascent: layout.ascent,
        descent: layout.descent,
        runs,
        len: layout.len,
    };
    let spaced = WrappedLineLayout {
        unwrapped_layout: Arc::new(unwrapped),
        wrap_boundaries: line.wrap_boundaries.clone(),
        wrap_width: line.wrap_width,
    };
    let layout: &mut Arc<WrappedLineLayout> = &mut line;
    *layout = Arc::new(spaced);
    line
}

/// `line` with the spaces of drawings in it as wide as the drawings: what
/// follows each moved on by as much as it's wider than its space, and the
/// line as much wider. Its text starts `from` bytes into its line's,
/// which `widths` are of: where each drawing is, and how wide.
fn widened(mut line: WrappedLine, from: usize, widths: &[(usize, f32)]) -> WrappedLine {
    let row = from..from + line.text.len();
    if !widths.iter().any(|(at, _)| row.contains(at)) {
        return line;
    }
    let layout = &line.unwrapped_layout;
    // How far on what's from each drawing's end in the row is moved.
    let moves: Vec<(usize, f32)> = widths
        .iter()
        .filter(|(at, _)| row.contains(at))
        .map(|&(at, width)| {
            let (start, end) = (at - from, at - from + DRAWN.len_utf8());
            (end, width - (x_at(layout, end) - x_at(layout, start)))
        })
        .collect();
    let shift = |index: usize| -> f32 {
        moves
            .iter()
            .filter(|(end, _)| *end <= index)
            .map(|(_, by)| by)
            .sum()
    };
    let runs = layout
        .runs
        .iter()
        .map(|run| ShapedRun {
            font_id: run.font_id,
            glyphs: run
                .glyphs
                .iter()
                .map(|glyph| ShapedGlyph {
                    position: point(glyph.position.x + px(shift(glyph.index)), glyph.position.y),
                    ..glyph.clone()
                })
                .collect(),
        })
        .collect();
    let widened = LineLayout {
        font_size: layout.font_size,
        width: (layout.width + px(shift(usize::MAX))).max(px(0.0)),
        ascent: layout.ascent,
        descent: layout.descent,
        runs,
        len: layout.len,
    };
    let layout = WrappedLineLayout {
        unwrapped_layout: Arc::new(widened),
        wrap_boundaries: line.wrap_boundaries.clone(),
        wrap_width: line.wrap_width,
    };
    let wrapped: &mut Arc<WrappedLineLayout> = &mut line;
    *wrapped = Arc::new(layout);
    line
}

/// How far across `layout` the glyph at or after `index` in its text
/// starts, or its width if none is.
fn x_at(layout: &LineLayout, index: usize) -> f32 {
    layout
        .runs
        .iter()
        .flat_map(|run| &run.glyphs)
        .filter(|glyph| glyph.index >= index)
        .map(|glyph| f32::from(glyph.position.x))
        .reduce(f32::min)
        .unwrap_or(f32::from(layout.width))
}

/// `c` goes on the letter before it, in the same cluster.
fn combining(c: char) -> bool {
    matches!(
        u32::from(c),
        0x300..=0x36f | 0x1ab0..=0x1aff | 0x1dc0..=0x1dff | 0x20d0..=0x20ff | 0xfe20..=0xfe2f
    )
}

/// A karaoke sweep of `text`'s is part way through.
fn sweeping(text: &Text) -> bool {
    text.spans
        .iter()
        .any(|span| span.look.and_then(|look| look.singing()).is_some_and(swept))
}

/// Where `styled`'s clip shows on the picture, and whether it's inverse.
fn clip_on_picture(styled: &Styled, place: &TextPlace) -> Option<(Bounds<Pixels>, bool)> {
    styled.clip.map(|clip| {
        let [left, top, right, bottom] = clip.rect;
        let (x1, y1) = on_picture(styled, place, (left, top));
        let (x2, y2) = on_picture(styled, place, (right, bottom));
        let bounds = Bounds::from_corners(
            point(px(x1.min(x2)), px(y1.min(y2))),
            point(px(x1.max(x2)), px(y1.max(y2))),
        );
        (bounds, clip.inverse)
    })
}

/// The edges of the drawing `styled`'s vector clip clips to on the
/// picture, its curves cut into lines no further than a tenth of a pixel
/// from them, and whether it's inverse.
fn shape_on_picture(styled: &Styled, place: &TextPlace) -> Option<(Arc<[Edge]>, bool)> {
    styled.shape_clip.as_ref().map(|clip| {
        let mut edges = Vec::new();
        let map = |[x, y]: [f32; 2]| {
            let (x, y) = on_picture(styled, place, (x, y));
            [x, y]
        };
        clip.drawing.edges(map, CURVE_TOLERANCE, &mut edges);
        (Arc::from(edges), clip.inverse)
    })
}

/// How far a clip's drawing's curves are from the lines they're cut into,
/// at most, in pixels.
const CURVE_TOLERANCE: f32 = 0.1;

/// How far across rows `fills`, each unwrapped, go from the left of where
/// they're lined up across `width` as `align` says: from the leftmost to
/// the rightmost.
fn extent(fills: &[Rc<WrappedLine>], width: f32, align: TextAlign) -> (f32, f32) {
    fills
        .iter()
        .map(|fill| f32::from(fill.unwrapped_layout.width))
        .map(|row| {
            let left = match align {
                TextAlign::Left => 0.0,
                TextAlign::Center => (width - row) / 2.0,
                TextAlign::Right => width - row,
            };
            (left, left + row)
        })
        .reduce(|(left, right), (l, r)| (left.min(l), right.max(r)))
        .unwrap_or_default()
}

/// Where each row of `text` starts and ends in it, in bytes: each of its
/// parts between line breaks, which `parts` are shaped from unwrapped, a
/// row, or rows wrapped at spaces across `width` as `wrap` says.
fn rows_of(text: &str, parts: &[Rc<WrappedLine>], width: f32, wrap: Wrap) -> Vec<Range<usize>> {
    let mut rows = Vec::with_capacity(parts.len());
    let mut start = 0;
    for (part, shaped) in text.split('\n').zip(parts) {
        let layout = &shaped.unwrapped_layout;
        if wrap == Wrap::Never || f32::from(layout.width) <= width {
            rows.push(start..start + part.len());
        } else {
            let words = words(part, layout);
            rows.extend(
                wrapped(&words, width, wrap)
                    .into_iter()
                    .map(|row| start + words[row.start].start..start + words[row.end - 1].end),
            );
        }
        start += part.len() + 1;
    }
    rows
}

/// A word of a part of a line: where it starts and ends in it, in bytes,
/// and how far across it the part's shaped, unwrapped.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Word {
    start: usize,
    end: usize,
    left: f32,
    right: f32,
}

/// The words of `part`, between its spaces, and how far across them
/// `layout`, its shape, goes.
fn words(part: &str, layout: &gpui::LineLayout) -> Vec<Word> {
    let mut edges: Vec<(usize, f32)> = layout
        .runs
        .iter()
        .flat_map(|run| &run.glyphs)
        .map(|glyph| (glyph.index, f32::from(glyph.position.x)))
        .collect();
    edges.sort_by_key(|(index, _)| *index);
    let width = f32::from(layout.width);
    // Where the first glyph from `at` on starts, or the part ends.
    let x = |at: usize| {
        let next = edges.partition_point(|(index, _)| *index < at);
        edges.get(next).map_or(width, |(_, x)| *x)
    };
    let mut words = Vec::new();
    let mut start = None;
    for (at, c) in part.char_indices().chain([(part.len(), ' ')]) {
        match (c == ' ', start) {
            (false, None) => start = Some(at),
            (true, Some(from)) => {
                words.push(Word {
                    start: from,
                    end: at,
                    left: x(from),
                    right: x(at),
                });
                start = None;
            }
            _ => {}
        }
    }
    words
}

/// Which of `words` each row has, wrapped across `width` as `wrap` says:
/// as many to a row as fit, or as few rows as that takes, evened.
fn wrapped(words: &[Word], width: f32, wrap: Wrap) -> Vec<Range<usize>> {
    match wrap {
        Wrap::Full | Wrap::Never => filled(words, width, false),
        Wrap::Even => evened(words, filled(words, width, false), false),
        Wrap::EvenBelow => evened(words, filled(words, width, true), true),
    }
}

/// `rows` of `words` evened as libass evens them: a word moved from a row
/// to the one below (or, `below`, up from it) while that brings the two
/// nearer the same width, so those above (or below) are the wider.
fn evened(words: &[Word], mut rows: Vec<Range<usize>>, below: bool) -> Vec<Range<usize>> {
    let width = |row: &Range<usize>| words[row.end - 1].right - words[row.start].left;
    let mut moved = true;
    while moved {
        moved = false;
        for at in 1..rows.len() {
            let (upper, lower) = (rows[at - 1].clone(), rows[at].clone());
            let (to_upper, to_lower) = if below {
                (upper.start..upper.end + 1, lower.start + 1..lower.end)
            } else {
                (upper.start..upper.end - 1, lower.start - 1..lower.end)
            };
            if to_upper.is_empty() || to_lower.is_empty() {
                continue;
            }
            let apart = (width(&upper) - width(&lower)).abs();
            if (width(&to_upper) - width(&to_lower)).abs() < apart {
                (rows[at - 1], rows[at]) = (to_upper, to_lower);
                moved = true;
            }
        }
    }
    rows
}

/// Which of `words` each row has, as many to a row as fit across `width`
/// from the top, or (`up`) from the bottom; a word wider than that is a
/// row of its own.
fn filled(words: &[Word], width: f32, up: bool) -> Vec<Range<usize>> {
    let mut rows = Vec::new();
    if up {
        let mut end = words.len();
        for at in (0..end.saturating_sub(1)).rev() {
            if words[end - 1].right - words[at].left > width {
                rows.push(at + 1..end);
                end = at + 1;
            }
        }
        rows.push(0..end);
        rows.reverse();
    } else {
        let mut start = 0;
        for at in 1..words.len() {
            if words[at].right - words[start].left > width {
                rows.push(start..at);
                start = at;
            }
        }
        rows.push(start..words.len());
    }
    rows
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

/// Part of a row of it is sung, and part not.
fn swept(singing: Singing) -> bool {
    singing.part > 0.0 && singing.part < 1.0
}

/// A run for each span of `text` within `range`, in `font` and the color
/// of its look `color` picks, carried as `ycbcr` says, kerned as its
/// script says and without ligatures where its letters are spaced apart.
fn runs(
    text: &Text,
    range: Range<usize>,
    (font, ycbcr): (&Font, Option<(YCbCr, YCbCr)>),
    color: Color,
) -> Vec<TextRun> {
    let kerned = text.styled.as_ref().is_some_and(|styled| styled.kerning);
    let mut end = 0;
    text.spans
        .iter()
        .filter_map(|span| {
            let start = end;
            end += span.len;
            let len = end.min(range.end).saturating_sub(start.max(range.start));
            (len > 0).then_some((span, len, start >= range.start))
        })
        .map(|(span, len, first)| TextRun {
            len,
            font: Font {
                weight: if span.bold {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                },
                style: if span.italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                },
                features: FEATURES[usize::from(kerned)]
                    [usize::from(span.look.is_some_and(|look| look.spacing != 0.0))]
                .clone(),
                ..font.clone()
            },
            color: rgba(carried(ycbcr, color(&span.look.unwrap_or(PLAIN), first))).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        })
        .collect()
}

/// Put each line where its alignment and margins, or `\pos`, say, in
/// the order they're drawn in, by layer, then ReadOrder; then those that
/// collide, on each layer, out of each other's way, where `places` had
/// them if they still can be, and `places` where they go.
fn place_lines(lines: &mut [Line], place: &TextPlace, places: &mut Places) {
    lines.sort_by_key(|line| (line.styled.layer, line.styled.read_order));
    for line in lines.iter_mut() {
        line.origin = alone(line, place);
    }
    std::mem::swap(&mut places.now, &mut places.before);
    places.now.clear();
    let mut used = Vec::with_capacity(lines.len());
    for layer in lines.chunk_by_mut(|a, b| a.styled.layer == b.styled.layer) {
        used.clear();
        collide(layer, &places.before, &mut used, &mut places.now);
    }
}

/// Which of a numeric keypad's rows a line's alignment is in: 0 at the
/// bottom.
fn row(line: &Line) -> u8 {
    (line.styled.alignment.clamp(1, 9) - 1) / 3
}

/// Where a line goes by its alignment and margins, or `\pos`, as if it
/// were the only one, and as far as its Banner or Scroll has moved it
/// one way: the left of where it wraps, and its top.
fn alone(line: &Line, place: &TextPlace) -> (f32, f32) {
    let (x, y) = still(line, place);
    let Some(scroll) = line.styled.scroll.as_deref() else {
        return (x, y);
    };
    let styled = line.styled;
    let (canvas_width, canvas_height) = styled.canvas;
    let video = place.framing.and_then(|framing| framing.pixels());
    let across = |x| on_picture(styled, place, (x, 0.0)).0;
    let down = |y| on_picture(styled, place, (0.0, y)).1;
    let (left, right) = line.extent;
    let [top, bottom] = scroll.between;
    match scroll.direction {
        ScrollDirection::Left => {
            let shift = scroll.shift(canvas_width, video.map(|(width, _)| width));
            (across(canvas_width - shift) - left, y)
        }
        ScrollDirection::Right => {
            let shift = scroll.shift(canvas_width, video.map(|(width, _)| width));
            (across(shift) - right, y)
        }
        ScrollDirection::Up => {
            let shift = scroll.shift(canvas_height, video.map(|(_, height)| height));
            (x, down(bottom - shift))
        }
        ScrollDirection::Down => {
            let shift = scroll.shift(canvas_height, video.map(|(_, height)| height));
            (x, down(top + shift) - line.height)
        }
    }
}

/// Where a line goes by its alignment and margins, or `\pos`, as if it
/// were the only one: the left of where it wraps, and its top.
fn still(line: &Line, place: &TextPlace) -> (f32, f32) {
    let visible = place.visible;
    let (left, top) = (f32::from(visible.left()), f32::from(visible.top()));
    let (width, height) = (
        f32::from(visible.size.width),
        f32::from(visible.size.height),
    );
    let styled = line.styled;
    let (across, down) = line.scale;
    let [margin_left, margin_right, margin_vertical] = styled.margins;
    let (wrap, tall) = (line.wrap_width, line.height);
    let x = match styled.position {
        Some(at) => {
            let (x, _) = on_picture(styled, place, at);
            match align(styled.alignment) {
                TextAlign::Left => x,
                TextAlign::Center => x - wrap / 2.0,
                TextAlign::Right => x - wrap,
            }
        }
        None if wrap > width - (margin_left + margin_right) * across => left + (width - wrap) / 2.0,
        None => left + margin_left * across,
    };
    let y = match (styled.position, row(line)) {
        (Some(at), row) => {
            let (_, y) = on_picture(styled, place, at);
            match row {
                0 => y - tall,
                1 => y - tall / 2.0,
                _ => y,
            }
        }
        (None, 0) => {
            let lifted = place.controls_top.map_or(f32::INFINITY, |controls| {
                f32::from(controls) - line.font_size * ABOVE_CONTROLS
            });
            (top + height - margin_vertical * down).min(lifted) - tall
        }
        (None, 1) => top + (height - tall) / 2.0,
        (None, _) => top + margin_vertical * down,
    };
    (x, y)
}

impl Line<'_> {
    fn area(&self) -> Area {
        let (x, y) = self.origin;
        Area {
            top: y,
            bottom: y + self.height,
            left: x + self.extent.0,
            right: x + self.extent.1,
        }
    }
}

/// `lines` of one layer that collide moved out of each other's way, as
/// libass moves them: those `kept` from before (by ReadOrder, with their
/// heights) where they were, unless they've grown or shrunk or would
/// overlap one there already, then each of the rest past those it would
/// overlap, up from the bottom and down from the top and middle; where
/// each went, in `used` and added to `placed`.
fn collide(
    lines: &mut [Line],
    kept: &[(i32, f32, Area)],
    used: &mut Vec<Area>,
    placed: &mut Vec<(i32, f32, Area)>,
) {
    for line in lines.iter_mut() {
        line.kept = line
            .styled
            .read_order
            .and_then(|order| kept.iter().find(|(kept, ..)| *kept == order))
            .filter(|(_, height, _)| *height == line.height)
            .map(|&(.., was)| was)
            .filter(|was| !used.iter().any(|used| was.overlaps(*used)));
        used.extend(line.kept);
    }
    used.sort_by(|a, b| a.top.total_cmp(&b.top));
    for line in lines.iter_mut() {
        if !line.styled.collides {
            continue;
        }
        let area = line
            .kept
            .unwrap_or_else(|| fit(line.area(), used, row(line) == 0));
        line.origin.1 = area.top;
        if let Some(order) = line.styled.read_order {
            placed.push((order, line.height, area));
        }
    }
}

/// Where `area` goes to clear the `used` areas, in order from the top, as
/// libass fits it in: down (or `up`) past each in turn from the top (or
/// bottom) that it would still overlap. It's then used too.
fn fit(area: Area, used: &mut Vec<Area>, up: bool) -> Area {
    let height = area.bottom - area.top;
    let mut at = area;
    let mut past = |other: &Area| {
        if at.overlaps(*other) {
            (at.top, at.bottom) = if up {
                (other.top - height, other.top)
            } else {
                (other.bottom, other.bottom + height)
            };
        }
    };
    if up {
        used.iter().rev().for_each(&mut past);
    } else {
        used.iter().for_each(&mut past);
    }
    let index = used.partition_point(|other| other.top <= at.top);
    used.insert(index, at);
    at
}

/// How rows line up across where they wrap, as a numeric keypad's columns.
fn align(alignment: u8) -> TextAlign {
    match alignment % 3 {
        1 => TextAlign::Left,
        2 => TextAlign::Center,
        _ => TextAlign::Right,
    }
}

/// The left of each row `line` wraps into, and its width, lined up across
/// `width` from `x` as `align` says, as gpui lines them up.
fn rows(line: &WrappedLine, x: f32, width: f32, align: TextAlign) -> Vec<(f32, f32)> {
    row_widths(line)
        .into_iter()
        .map(|row| match align {
            TextAlign::Left => (x, row),
            TextAlign::Center => (x + (width - row) / 2.0, row),
            TextAlign::Right => (x + width - row, row),
        })
        .collect()
}

/// Copies of a text drawn around itself, `across` and `down` from it at
/// most, in rings close enough together that nothing shows between them.
fn ring([across, down]: [f32; 2]) -> Vec<(f32, f32)> {
    let widest = across.max(down);
    if widest <= 0.0 {
        return Vec::new();
    }
    let rings = (widest / OUTLINE_RING).ceil().clamp(1.0, OUTLINE_RINGS);
    let mut offsets = Vec::new();
    for ring in 1..=rings as usize {
        let part = ring as f32 / rings;
        let steps = if widest * part <= 2.0 { 8 } else { 16 };
        offsets.extend((0..steps).map(|step| {
            let angle = TAU * step as f32 / steps as f32;
            (across * part * angle.cos(), down * part * angle.sin())
        }));
    }
    offsets
}

/// What a line draws, back to front: its shadow, its outline or boxes, its
/// text, and its underlines and strikethroughs, which are outlined and
/// shadowed with it; or for BorderStyle 4, a box behind it all; clipped to
/// its rectangle and drawing, if it is. Its shadow and outline are each one shape `in_pixels`, copies of
/// its text on screen.
fn marks(line: &Line, in_pixels: bool) -> Vec<TextMark> {
    let parts = parts(line, align(line.styled.alignment));
    let placed = placed(line, &parts);
    let text = |wrapped: &Rc<WrappedLine>, top: f32, offset: (f32, f32)| {
        row_mark(line, wrapped, top, offset)
    };
    let fill = |bounds, color| background(line, bounds, color);
    // Each part's underlines and strikethroughs, and the runs they're of.
    let ruled: Vec<(Bounds<Pixels>, Run)> = line
        .fills
        .iter()
        .zip(&parts)
        .flat_map(|(wrapped, part)| rule_bounds(wrapped, part, line))
        .collect();
    let mut marks = Vec::new();
    if line.styled.border_style == BorderStyle::Box {
        marks.extend(box_marks(line, &parts));
    } else {
        if line.styled.border_style == BorderStyle::Back {
            marks.extend(back(line, &parts).map(|(bounds, color)| fill(bounds, color)));
        }
        if in_pixels {
            marks.extend(shapes(line, &parts, &ruled, &placed));
        } else {
            marks.extend(copies(line, &parts, &ruled, &placed));
        }
    }
    for (wrapped, part) in line.fills.iter().zip(&parts) {
        marks.push(text(wrapped, part.top, (0.0, 0.0)));
    }
    marks.extend(
        placed
            .iter()
            .map(|drawn| drawn_mark(line, drawn, (0.0, 0.0), fill_of(&drawn.look, drawn.first))),
    );
    marks.extend(
        ruled
            .iter()
            .map(|&(bounds, run)| fill(bounds, fill_of(&run.look, run.first))),
    );
    marks.extend(sweeps(line, &parts, &ruled, &placed));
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

/// `line`'s shadow and outline as copies of its text, rules and drawings
/// (`placed`), as gpui draws them: its outline in rings around them, its
/// shadow `line.shadow` off, around them too where it's opaque, once where
/// it's see-through so it doesn't darken where copies would overlap.
fn copies(
    line: &Line,
    parts: &[Part],
    ruled: &[(Bounds<Pixels>, Run)],
    placed: &[Placed],
) -> Vec<TextMark> {
    let text = |wrapped: &Rc<WrappedLine>, top: f32, offset: (f32, f32)| {
        row_mark(line, wrapped, top, offset)
    };
    let fill = |bounds, color| background(line, bounds, color);
    let mut marks = Vec::new();
    let shadowed = (line.shadow[0], line.shadow[1]);
    let opaque = line
        .text
        .spans
        .iter()
        .all(|span| span.look.unwrap_or(PLAIN).shadow & 0xff == 0xff);
    let outlined = line.outline.iter().any(|&width| width > 0.0);
    let ring = ring(line.outline);
    let mut around = vec![(0.0, 0.0)];
    if opaque {
        around.extend(&ring);
    }
    for (shadow, part) in line.shadows.iter().zip(parts) {
        for &(dx, dy) in &around {
            marks.push(text(shadow, part.top, (dx + shadowed.0, dy + shadowed.1)));
        }
    }
    if !line.shadows.is_empty() {
        for drawn in placed {
            marks.extend(around.iter().map(|&(dx, dy)| {
                let offset = (dx + shadowed.0, dy + shadowed.1);
                drawn_mark(line, drawn, offset, drawn.look.shadow)
            }));
        }
        let grown = if opaque { line.outline } else { [0.0; 2] };
        marks.extend(ruled.iter().map(|&(bounds, run)| {
            fill(
                grow(bounds, grown) + point(px(shadowed.0), px(shadowed.1)),
                run.look.shadow,
            )
        }));
    }
    for (outline, part) in line.outlines.iter().zip(parts) {
        marks.extend(ring.iter().map(|&offset| text(outline, part.top, offset)));
    }
    if !line.outlines.is_empty() {
        for drawn in placed {
            let color = outline_of(&drawn.look, drawn.first);
            marks.extend(
                ring.iter()
                    .map(|&offset| drawn_mark(line, drawn, offset, color)),
            );
        }
    }
    if outlined {
        marks.extend(ruled.iter().map(|&(bounds, run)| {
            fill(grow(bounds, line.outline), outline_of(&run.look, run.first))
        }));
    }
    marks
}

/// `line`'s shadow and outline, each one shape: its shadow, of its
/// outlined letters, rules and drawings (`placed`), `line.shadow` off; its
/// outline, around them, cut out under its fill where that's see-through.
fn shapes(
    line: &Line,
    parts: &[Part],
    ruled: &[(Bounds<Pixels>, Run)],
    placed: &[Placed],
) -> Vec<TextMark> {
    let rows = |rows: &[Rc<WrappedLine>], offset: (f32, f32)| -> Vec<TextMark> {
        rows.iter()
            .zip(parts)
            .map(|(row, part)| row_mark(line, row, part.top, offset))
            .collect()
    };
    let rules = |(dx, dy): (f32, f32), color: &dyn Fn(Run) -> u32| -> Vec<TextMark> {
        let off = point(px(dx), px(dy));
        ruled
            .iter()
            .map(|&(bounds, run)| background(line, bounds + off, color(run)))
            .collect()
    };
    let drawings = |offset: (f32, f32), color: &dyn Fn(&Placed) -> u32| -> Vec<TextMark> {
        placed
            .iter()
            .map(|drawn| drawn_mark(line, drawn, offset, color(drawn)))
            .collect()
    };
    let mut shapes = Vec::new();
    let [dx, dy] = line.shadow;
    if !line.shadows.is_empty() {
        let mut marks = rows(&line.shadows, (dx, dy));
        marks.extend(rules((dx, dy), &|run| run.look.shadow));
        marks.extend(drawings((dx, dy), &|drawn| drawn.look.shadow));
        shapes.push(TextMark::Shape {
            marks,
            grown: line.outline,
            cut: Vec::new(),
        });
    }
    if line.outline.iter().any(|&width| width > 0.0) {
        let mut marks = rows(&line.outlines, (0.0, 0.0));
        marks.extend(rules((0.0, 0.0), &|run| outline_of(&run.look, run.first)));
        marks.extend(drawings((0.0, 0.0), &|drawn| {
            outline_of(&drawn.look, drawn.first)
        }));
        let mut cut = rows(&line.fills, (0.0, 0.0));
        cut.extend(rules((0.0, 0.0), &|run| fill_of(&run.look, run.first)));
        cut.extend(drawings((0.0, 0.0), &|drawn| {
            fill_of(&drawn.look, drawn.first)
        }));
        shapes.push(TextMark::Shape {
            marks,
            grown: line.outline,
            cut,
        });
    }
    shapes
}

/// A row of `line` shaped as `wrapped`, from `top`, `offset` from where it
/// goes.
fn row_mark(line: &Line, wrapped: &Rc<WrappedLine>, top: f32, (dx, dy): (f32, f32)) -> TextMark {
    let line_height = px(line.line_height);
    let (x, _) = line.origin;
    TextMark::Line {
        line: wrapped.clone(),
        area: Bounds {
            origin: point(px(x + dx), px(top + dy)),
            size: size(px(line.wrap_width), wrapped.size(line_height).height),
        },
        line_height,
        align: align(line.styled.alignment),
        lowered: px(line.lowered),
    }
}

/// Where `line`'s karaoke sweeps are part way through: as far across
/// each sweeping run's first row as it's sung, and a line up and down past
/// it for what letters go over, its letters, underlines and
/// strikethroughs (of those `ruled`) and drawings (of those `placed`) in
/// their fills.
fn sweeps(
    line: &Line,
    parts: &[Part],
    ruled: &[(Bounds<Pixels>, Run)],
    placed: &[Placed],
) -> Vec<TextMark> {
    let height = line.line_height;
    let mut marks = Vec::new();
    for (at, (sung, part)) in line.sung.iter().zip(parts).enumerate() {
        for run in &part.runs {
            let Some(singing) = run.look.singing().filter(|&singing| swept(singing)) else {
                continue;
            };
            let Some(&(left, _)) = part.rows.get(run.row).filter(|_| run.first) else {
                continue;
            };
            let (top, bottom) = part.row;
            let down = run.row as f32 * height;
            let x = left + run.start;
            let across = (run.end - run.start) * singing.part;
            let bounds = Bounds::from_corners(
                point(px(x), px(top + down - height)),
                point(px(x + across), px(bottom + down + height)),
            );
            let mut sung = vec![row_mark(line, sung, part.top, (0.0, 0.0))];
            sung.extend(
                ruled
                    .iter()
                    .filter(|(_, ruled)| ruled == run)
                    .map(|&(rule, run)| background(line, rule, run.look.fill)),
            );
            sung.extend(
                placed
                    .iter()
                    .filter(|drawn| {
                        drawn.part == at && (drawn.look, drawn.first) == (run.look, run.first)
                    })
                    .map(|drawn| drawn_mark(line, drawn, (0.0, 0.0), drawn.look.fill)),
            );
            marks.push(TextMark::Clipped {
                bounds,
                inverse: false,
                marks: sung,
            });
        }
    }
    marks
}

/// The parts of `line` between its line breaks, lined up as `align` says,
/// one under the other.
fn parts(line: &Line, align: TextAlign) -> Vec<Part> {
    let (x, mut y) = line.origin;
    line.fills
        .iter()
        .zip(&line.starts)
        .zip(&line.heights)
        .map(|((fill, &start), &(drop, tall))| {
            let row = (y, y + tall);
            y += tall;
            let rows = rows(fill, x, line.wrap_width, align);
            let runs = glyph_runs(fill, (&line.text.spans, start), &rows);
            Part {
                top: row.0 + drop,
                row,
                rows,
                runs,
            }
        })
        .collect()
}

/// A drawing of a line where it's drawn: its edges, around them, how its
/// span looks, whether that starts in its row, and which of the line's
/// parts that is.
struct Placed {
    edges: Arc<[Edge]>,
    bounds: Bounds<Pixels>,
    look: Look,
    first: bool,
    part: usize,
}

/// Where `line`'s drawings are drawn, laid out in `parts`: each from where
/// its space starts, as far above the baseline as libass puts it, which
/// is as far as it's tall less how far it's lowered, wherever its points
/// start; those that draw nothing left out.
fn placed(line: &Line, parts: &[Part]) -> Vec<Placed> {
    line.drawings
        .iter()
        .filter_map(|sized| {
            let at = sized.drawn.at;
            let index = line
                .starts
                .partition_point(|&start| start <= at)
                .checked_sub(1)?;
            let (fill, part, start) = (
                line.fills.get(index)?,
                parts.get(index)?,
                line.starts[index],
            );
            let &(left, _) = part.rows.first()?;
            let pen = left + x_at(&fill.unwrapped_layout, at - start);
            let baseline = part.top + line.ascent;
            let (across, down) = sized.scale;
            let map = |[x, y]: [f32; 2]| [pen + x * across, baseline + y * down - sized.above];
            let [l, t, r, b] = sized.drawn.drawing.bounds()?;
            let ([l, t], [r, b]) = (map([l, t]), map([r, b]));
            let bounds = Bounds::from_corners(
                point(px(l.min(r)), px(t.min(b))),
                point(px(l.max(r)), px(t.max(b))),
            );
            let mut edges = Vec::new();
            sized.drawn.drawing.edges(map, CURVE_TOLERANCE, &mut edges);
            if edges.is_empty() {
                return None;
            }
            let (look, first) = look_at(&line.text.spans, at, start);
            Some(Placed {
                edges: edges.into(),
                bounds,
                look,
                first,
                part: index,
            })
        })
        .collect()
}

/// How the span of `spans` that `at` is in looks, and whether it starts
/// in a part of their line from `start` on.
fn look_at(spans: &[Span], at: usize, start: usize) -> (Look, bool) {
    let mut end = 0;
    for span in spans {
        let from = end;
        end += span.len;
        if at < end {
            return (span.look.unwrap_or(PLAIN), from >= start);
        }
    }
    (PLAIN, true)
}

/// `drawn` filled in `color`, `offset` from where it's drawn.
fn drawn_mark(line: &Line, drawn: &Placed, (dx, dy): (f32, f32), color: u32) -> TextMark {
    let edges = if (dx, dy) == (0.0, 0.0) {
        Arc::clone(&drawn.edges)
    } else {
        drawn
            .edges
            .iter()
            .map(|edge| edge.map(|[x, y]| [x + dx, y + dy]))
            .collect()
    };
    TextMark::Shaped {
        edges,
        inverse: false,
        marks: vec![background(
            line,
            drawn.bounds + point(px(dx), px(dy)),
            color,
        )],
    }
}

/// A box `bounds` in `color`.
fn background(line: &Line, bounds: Bounds<Pixels>, color: u32) -> TextMark {
    TextMark::Background {
        bounds,
        radius: px(0.),
        color: rgba(carried(line.ycbcr, color)).into(),
    }
}

/// `color`, chosen for a picture in the first encoding of `ycbcr`, as it
/// shows on one in the second; as it is without them.
fn carried(ycbcr: Option<(YCbCr, YCbCr)>, color: u32) -> u32 {
    ycbcr.map_or(color, |(script, video)| script.carried(video, color))
}

/// The boxes of a line of BorderStyle 3, their shadows under them all.
fn box_marks(line: &Line, parts: &[Part]) -> Vec<TextMark> {
    let boxes = boxes(line, parts);
    let (across, down) = line.borders;
    let shadows = boxes.iter().filter_map(|&(bounds, run)| {
        let [dx, dy] = run.look.shadow_offset;
        ([dx, dy] != [0.0; 2]).then(|| {
            background(
                line,
                bounds + point(px(dx * across), px(dy * down)),
                run.look.shadow,
            )
        })
    });
    let fronts = boxes
        .iter()
        .map(|&(bounds, run)| background(line, bounds, outline_of(&run.look, run.first)));
    shadows.chain(fronts).collect()
}

/// A part of a line between line breaks, laid out: the top of its
/// letters, the top and bottom of its row, its rows' lefts and widths, and
/// its runs of glyphs that look the same.
struct Part {
    top: f32,
    row: (f32, f32),
    rows: Vec<(f32, f32)>,
    runs: Vec<Run>,
}

/// Glyphs in a row of a part that look the same: the row, where the first
/// is in the part's text, in bytes, where they start and end from its
/// left, how they look, and whether their span starts in the part.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    row: usize,
    at: usize,
    start: f32,
    end: f32,
    look: Look,
    first: bool,
}

/// `bounds` grown by `across` and `down` on each side.
fn grow(bounds: Bounds<Pixels>, [across, down]: [f32; 2]) -> Bounds<Pixels> {
    Bounds {
        origin: bounds.origin - point(px(across), px(down)),
        size: bounds.size + size(px(2.0 * across), px(2.0 * down)),
    }
}

/// A box behind each run of `line`'s glyphs that have outlines or shadows,
/// as far out as its outline is wide across and down, a pixel at least, and
/// how it looks; only those of its first and last rows but empty ones
/// reach out above and below. As in VSFilter, each glyph's box, and how far
/// out it reaches, is as much bigger again as its letters are scaled, from
/// where it starts and from the top of its row.
fn boxes(line: &Line, parts: &[Part]) -> Vec<(Bounds<Pixels>, Run)> {
    let (across, down) = line.borders;
    let scale = line.styled.scale;
    let filled = || {
        parts.iter().enumerate().flat_map(|(at, part)| {
            part.rows
                .iter()
                .enumerate()
                .filter(|(_, (_, width))| *width > 0.0)
                .map(move |(row, _)| (at, row))
        })
    };
    let (first, last) = (filled().next(), filled().last());
    let mut boxes: Vec<(Bounds<Pixels>, Run)> = Vec::new();
    let pieces = line.fills.iter().zip(&line.starts).zip(parts).enumerate();
    for (at, ((fill, &start), part)) in pieces {
        let begun = boxes.len();
        for glyph in glyphs(fill, (&line.text.spans, start), &part.rows) {
            let look = glyph.look;
            if look.outline_width == [0.0; 2] && look.shadow_offset == [0.0; 2] {
                continue;
            }
            let Some(&(left, _)) = part.rows.get(glyph.row) else {
                continue;
            };
            let [beside, pad] = look.outline_width;
            let (beside, pad) = (
                (beside * across * scale).max(1.0),
                (pad * down * scale).max(1.0),
            );
            let above = if first == Some((at, glyph.row)) {
                pad
            } else {
                0.0
            };
            let below = if last == Some((at, glyph.row)) {
                pad
            } else {
                0.0
            };
            let top = part.top + glyph.row as f32 * line.line_height;
            let x = left + glyph.start;
            // A drawing's as wide and tall as it is, as libass boxes it.
            let drawn = line
                .drawings
                .iter()
                .find(|sized| sized.drawn.at == start + glyph.at);
            let (right, top, bottom) = match drawn {
                Some(sized) => {
                    let baseline = top + line.ascent;
                    (
                        x + sized.advance,
                        baseline - sized.above,
                        baseline + sized.below,
                    )
                }
                None => (
                    x + (glyph.end - glyph.start) * scale,
                    top,
                    top + line.line_height * scale,
                ),
            };
            let bounds = Bounds::from_corners(
                point(px(x - beside), px(top - above)),
                point(px(right + beside), px(bottom + below)),
            );
            let ours = boxes.len() > begun;
            match boxes.last_mut() {
                Some((united, run))
                    if ours
                        && (run.look, run.first) == (look, glyph.first)
                        && bounds.left() <= united.right() =>
                {
                    *united = Bounds::from_corners(
                        point(
                            united.left().min(bounds.left()),
                            united.top().min(bounds.top()),
                        ),
                        point(
                            united.right().max(bounds.right()),
                            united.bottom().max(bounds.bottom()),
                        ),
                    );
                }
                _ => boxes.push((bounds, glyph)),
            }
        }
    }
    boxes
}

/// The box behind the whole of a line of BorderStyle 4: around its rows,
/// as far out as its last look's shadow is across and down
/// where that's past 0, in its shadow's color; none without rows.
fn back(line: &Line, parts: &[Part]) -> Option<(Bounds<Pixels>, u32)> {
    let look = line
        .text
        .spans
        .iter()
        .rev()
        .find_map(|span| span.look)
        .unwrap_or(PLAIN);
    let (left, right) = parts
        .iter()
        .flat_map(|part| &part.rows)
        .map(|&(left, width)| (left, left + width))
        .reduce(|(left, right), (l, r)| (left.min(l), right.max(r)))?;
    let (top, bottom) = (line.origin.1, line.origin.1 + line.height);
    let (across, down) = line.borders;
    let [x, y] = look.shadow_offset;
    let bounds = Bounds::from_corners(point(px(left), px(top)), point(px(right), px(bottom)));
    Some((
        grow(bounds, [(x * across).max(0.0), (y * down).max(0.0)]),
        look.shadow,
    ))
}

/// The runs of glyphs in each of the `rows` of a part of a line that look
/// the same. `spans` are the line's, and where in it the part starts.
fn glyph_runs(
    part: &WrappedLine,
    (spans, start): (&[Span], usize),
    rows: &[(f32, f32)],
) -> Vec<Run> {
    let mut runs = glyphs(part, (spans, start), rows);
    runs.dedup_by(|glyph, run| {
        let alike = (run.row, run.look, run.first) == (glyph.row, glyph.look, glyph.first);
        if alike {
            run.end = glyph.end;
        }
        alike
    });
    runs
}

/// Each glyph of a part of a line, as a run of its own: its row, where it
/// starts and ends in it, how its span looks, and whether that starts in
/// the part. `spans` are the line's, and where in it the part starts.
fn glyphs(part: &WrappedLine, (spans, start): (&[Span], usize), rows: &[(f32, f32)]) -> Vec<Run> {
    let layout = &part.unwrapped_layout;
    let count = layout.runs.iter().map(|run| run.glyphs.len()).sum();
    let mut glyphs: Vec<Run> = Vec::with_capacity(count);
    let mut boundaries = part.wrap_boundaries().iter().peekable();
    let (mut row, mut row_start) = (0, 0.0);
    let mut spans = spans.iter().scan(0, |end, span| {
        let first = *end >= start;
        *end += span.len;
        Some((*end, span.look.unwrap_or(PLAIN), first))
    });
    let mut span = spans.next();
    for (run_ix, run) in layout.runs.iter().enumerate() {
        for (glyph_ix, glyph) in run.glyphs.iter().enumerate() {
            if boundaries
                .next_if(|wrap| (wrap.run_ix, wrap.glyph_ix) == (run_ix, glyph_ix))
                .is_some()
            {
                row += 1;
                row_start = f32::from(glyph.position.x);
            }
            while span.is_some_and(|(end, _, _)| end <= start + glyph.index) {
                span = spans.next();
            }
            let (look, first) = span.map_or((PLAIN, true), |(_, look, first)| (look, first));
            let x = f32::from(glyph.position.x) - row_start;
            glyphs.push(Run {
                row,
                at: glyph.index,
                start: x,
                end: rows.get(row).map_or(x, |&(_, width)| width),
                look,
                first,
            });
        }
    }
    // Each but a row's last ends where the next starts.
    for at in 1..glyphs.len() {
        let next = glyphs[at];
        let glyph = &mut glyphs[at - 1];
        if glyph.row == next.row {
            glyph.end = next.start;
        }
    }
    glyphs
}

/// Where the underlines and strikethroughs of a part of `line` go: across
/// the runs of its glyphs that have them, centred on its font's underline
/// and halfway up its x-height, as thick as its underline; and how each
/// run looks.
fn rule_bounds(wrapped: &WrappedLine, part: &Part, line: &Line) -> Vec<(Bounds<Pixels>, Run)> {
    let layout = &wrapped.unwrapped_layout;
    let (ascent, descent) = (f32::from(layout.ascent), f32::from(layout.descent));
    let baseline = (line.line_height - ascent - descent) / 2.0 + ascent + line.lowered;
    let Rules {
        underline,
        strikeout,
        thickness,
    } = line.rules;
    let mut bounds = Vec::new();
    for run in &part.runs {
        let Some(&(left, _)) = part.rows.get(run.row) else {
            continue;
        };
        let top = part.top + run.row as f32 * line.line_height;
        let lines = [
            (run.look.underline, baseline + underline),
            (run.look.strikeout, baseline - strikeout),
        ];
        for (_, middle) in lines.into_iter().filter(|(on, _)| *on) {
            let rule = Bounds {
                origin: point(px(left + run.start), px(top + middle - thickness / 2.0)),
                size: size(px((run.end - run.start).max(0.0)), px(thickness)),
            };
            bounds.push((rule, *run));
        }
    }
    bounds
}

#[cfg(test)]
#[path = "tests/styled.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/styled_properties.rs"]
mod properties;
