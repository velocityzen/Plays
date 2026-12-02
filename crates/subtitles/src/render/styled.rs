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

use std::borrow::Cow;
use std::f32::consts::TAU;
use std::iter;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use gpui::{
    Blur, Bounds, Font, FontFeatures, FontId, FontStyle, FontWeight, LineLayout, Pixels,
    Projection, ShapedGlyph, ShapedRun, SharedString, TextAlign, TextRun, WindowTextSystem,
    WrappedLine, WrappedLineLayout, point, px, rgba, size,
};

use crate::ass::Edge;
use crate::cue::{
    BorderStyle, DRAWN, Drawn, Fonts, Look, ScrollDirection, Singing, Span, Styled, Text, Turn,
    Wrap,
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
    turn: Turn::NONE,
    blur: 0.0,
    be: 0,
    size: 0.0,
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
    /// How wide its outline is, and how far its shadow is, across and
    /// down, in pixels.
    outline: [f32; 2],
    shadow: [f32; 2],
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

/// How many pixels a unit of `styled`'s blurs is, across and down: its
/// LayoutRes, else the video's own, else its canvas, as libass has it.
fn blur_scale(styled: &Styled, place: &TextPlace) -> (f32, f32) {
    let units = styled
        .blurs
        .or_else(|| place.framing.and_then(|framing| framing.pixels()))
        .unwrap_or(styled.canvas);
    per(decoded(place), units)
}

/// The encoding `styled`'s colors were chosen for and its video's, if
/// there are both.
fn ycbcr_of(styled: &Styled, place: &TextPlace) -> Option<(YCbCr, YCbCr)> {
    styled
        .ycbcr
        .zip(place.framing.and_then(|framing| framing.ycbcr()))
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

/// The font `name`d: the one its track brings by that name, else the one
/// installed, else `family`.
fn family_of(
    name: &str,
    family: &SharedString,
    brought: Option<&Fonts>,
    text_system: &WindowTextSystem,
) -> SharedString {
    let found = |name: SharedString| {
        let found = !name.is_empty() && text_system.font_id(&gpui::font(name.clone())).is_ok();
        found.then_some(name)
    };
    brought
        .and_then(|fonts| fonts.named(name))
        .and_then(|name| found(SharedString::from(name.to_owned())))
        .or_else(|| found(SharedString::from(name.to_owned())))
        .unwrap_or_else(|| family.clone())
}

/// The faces `text`, a line of `styled`, is in: the font it names, then
/// each other its spans are in, each if it's installed or its track brings
/// it, else `family`; and which of them each of its `fonts` is, from 0,
/// the line's own.
fn faces(
    text: &Text,
    styled: &Styled,
    family: &SharedString,
    text_system: &WindowTextSystem,
) -> (Vec<Face>, Vec<usize>) {
    add_fonts(styled, text_system);
    let brought = styled.fonts.as_deref();
    let mut families = vec![family_of(&styled.font, family, brought, text_system)];
    let mut fonts = Vec::with_capacity(text.fonts.len() + 1);
    fonts.push(0);
    for font in &text.fonts {
        if *font == styled.font {
            fonts.push(0);
            continue;
        }
        let named = family_of(font, family, brought, text_system);
        let at = families.iter().position(|known| *known == named);
        fonts.push(at.unwrap_or_else(|| {
            families.push(named);
            families.len() - 1
        }));
    }
    let faces = families
        .into_iter()
        .map(|family| Face::of(gpui::font(family), text_system))
        .collect();
    (faces, fonts)
}

/// How each of `text`'s spans, a line of `styled`, is sized: in the face
/// `fonts` say its font is, as many times as tall as its line's letters as
/// its size is to its line's, a thousandth at least and, at most, as tall
/// as `tallest` times them.
fn sizings(text: &Text, styled: &Styled, fonts: &[usize], tallest: f32) -> Vec<Sizing> {
    text.spans
        .iter()
        .map(|span| Sizing {
            face: fonts.get(usize::from(span.font)).copied().unwrap_or(0),
            scale: span.look.map_or(1.0, |look| {
                let scale = look.size / styled.size;
                if scale.is_nan() {
                    1.0
                } else {
                    scale.clamp(1e-3, tallest.max(1.0))
                }
            }),
        })
        .collect()
}

/// Hands the fonts `styled`'s track brings to the text system, if they
/// aren't yet, one at a time so one that won't load keeps none of the
/// others out.
fn add_fonts(styled: &Styled, text_system: &WindowTextSystem) {
    let Some(fonts) = &styled.fonts else {
        return;
    };
    for font in fonts.take() {
        if let Err(err) = text_system.add_fonts(vec![Cow::Owned(font)]) {
            log::warn!("a subtitle track's font won't load: {err:#}");
        }
    }
}

fn shape<'a>(
    text: &'a Text,
    size: f32,
    family: &SharedString,
    place: &TextPlace,
    text_system: &WindowTextSystem,
) -> Option<Line<'a>> {
    let styled = text.styled.as_ref()?;
    let scale @ (across, down) = script_scale(styled, place);
    let (faces, fonts) = faces(text, styled, family, text_system);
    // No taller than the picture, whatever the script says.
    let tallest = f32::from(place.visible.size.height);
    let line_height = (styled.size * down * size).min(tallest);
    if line_height < 1.0 {
        return None;
    }
    // A script's font size is the height of a line: its font's win ascent
    // and descent, as libass sizes it, or its ascent and descent if it has
    // none.
    let font_size = line_height / faces[0].cell();
    let (ascent, lowered) = (font_size * faces[0].metrics[2], faces[0].lowered(font_size));
    // Each span in its own font and size.
    let sizings = sizings(text, styled, &fonts, tallest / line_height);
    let advances = advances(text, (&faces, &sizings), (line_height, font_size));
    let stretches = stretches(text, []);
    let (drawings, widths) = drawings_of(styled, &stretches, scale);
    let wrap_width = wrap_width(styled, place, across);
    let ycbcr = ycbcr_of(styled, place);
    let spacings = spacings(text, across * size);
    // Its spans', by their indices, as `sizings` are.
    let font_of = |span: usize| &sized(&faces, sizings[span], line_height).0.font;
    // Each part between line breaks, in a row of its own unless it's to
    // wrap, in which case each row is shaped on its own.
    let shape_range = |range: Range<usize>, color: Color, text_system: &WindowTextSystem| {
        let runs = runs(text, range.clone(), (&font_of, ycbcr), color);
        shape_rows(
            text,
            range,
            (px(font_size), &runs),
            (&advances, &spacings),
            &widths,
            text_system,
        )
    };
    let parts = shape_range(0..text.text.len(), fill_of, text_system);
    let rows = rows_of(&text.text, &parts, wrap_width, styled.wrap);
    let wrapped = rows.len() > parts.len();
    let shaped = |color: Color, text_system: &WindowTextSystem| {
        if wrapped {
            rows.iter()
                .flat_map(|row| shape_range(row.clone(), color, text_system))
                .collect()
        } else {
            shape_range(0..text.text.len(), color, text_system)
        }
    };
    let borders @ (x, y) = border_scale(styled, place);
    let outline = [styled.outline[0] * x, styled.outline[1] * y];
    let shadow = [styled.shadow[0] * x, styled.shadow[1] * y];
    let border_style = styled.border_style;
    let fills = if wrapped {
        shaped(fill_of, text_system)
    } else {
        parts
    };
    let shaped_if = |shown: bool, color: Color, text_system: &WindowTextSystem| {
        if shown {
            shaped(color, text_system)
        } else {
            Vec::new()
        }
    };
    let outlined = outline.iter().any(|&width| width > 0.0) && border_style != BorderStyle::Box;
    let outlines = shaped_if(outlined, outline_of, text_system);
    let shadowed = shadow != [0.0; 2] && border_style == BorderStyle::Outline;
    let shadows = shaped_if(shadowed, |look, _| look.shadow, text_system);
    let sung = shaped_if(sweeping(text), |look, _| look.fill, text_system);
    let cutting = outlined && place.as_shapes && cuts_out(text);
    let starts: Vec<usize> = rows.iter().map(|row| row.start).collect();
    let extent = extent(&fills, wrap_width, align(styled.alignment));
    let sized = (&faces[..], &sizings[..], line_height);
    let heights = row_heights(text, (&fills, &starts), &drawings, sized);
    let height = heights.iter().map(|(_, tall)| tall).sum();
    Some(Line {
        text,
        styled,
        fills,
        outlines,
        shadows,
        sung,
        cuts: shaped_if(cutting, cut_of, text_system),
        starts,
        heights,
        drawings,
        faces,
        sizings,
        scale,
        font_size,
        line_height,
        ascent,
        lowered,
        ycbcr,
        wrap_width,
        height,
        outline,
        shadow,
        borders,
        blurs: blur_scale(styled, place),
        extent,
        origin: (0.0, 0.0),
        about: styled.origin.map(|at| on_picture(styled, place, at)),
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
/// letters, as libass doesn't scale them with its fonts, and as much wider
/// as `stretches` stretch their spans; and where each is and how wide, for
/// the spaces they're in.
fn drawings_of<'a>(
    styled: &'a Styled,
    stretches: &Stretches,
    (across, down): (f32, f32),
) -> (Vec<Sized<'a>>, Vec<(usize, f32)>) {
    let (across, down) = (across * styled.scale, down * styled.scale);
    let drawings: Vec<Sized> = styled
        .drawings
        .iter()
        .map(|drawn| Sized::new(drawn, (across * stretch_at(stretches, drawn.at), down)))
        .collect();
    let widths = drawings
        .iter()
        .map(|sized| (sized.drawn.at, sized.advance))
        .collect();
    (drawings, widths)
}

/// How far below the top of each row of `fills`, which start in `text`
/// at `starts`, its letters' top is, and how tall it is, as libass makes a
/// row as tall as its glyphs: as far above the baseline as the highest of
/// its drawings and letters, and below it as the lowest, its letters sized
/// in `faces` as `sizings` say, its line's `line_height` pixels tall; for
/// a row of letters as big as its line's alone, a `line_height`, its
/// letters at its top.
fn row_heights(
    text: &Text,
    (fills, starts): (&[Rc<WrappedLine>], &[usize]),
    drawings: &[Sized],
    (faces, sizings, line_height): (&[Face], &[Sizing], f32),
) -> Vec<(f32, f32)> {
    let (face, font_size) = sized(faces, Sizing::LINE, line_height);
    let [.., win_ascent, win_descent] = face.metrics;
    let (ascent, descent) = (font_size * win_ascent, font_size * win_descent);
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
            let lettered = letters(text, row.clone(), drawings, (faces, sizings, line_height));
            if within().next().is_none() && lettered.is_none_or(|went| went == (ascent, descent)) {
                return (0.0, line_height);
            }
            let none = lettered.unwrap_or((f32::NEG_INFINITY, f32::NEG_INFINITY));
            let (above, below) = within().fold(none, |(above, below), sized| {
                (above.max(sized.above), below.max(sized.below))
            });
            (above - ascent, above + below)
        })
        .collect()
}

/// How far above and below the baseline the letters of `text` within
/// `row`, in bytes, go: as far as the win ascent and descent of the
/// highest's and lowest's faces at their sizes, as `sizings` size its
/// spans in `faces`, its line's letters `line_height` pixels tall; none if
/// all it has is `drawings`.
fn letters(
    text: &Text,
    row: Range<usize>,
    drawings: &[Sized],
    (faces, sizings, line_height): (&[Face], &[Sizing], f32),
) -> Option<(f32, f32)> {
    let mut end = 0;
    let mut went: Option<(f32, f32)> = None;
    let sizings = sizings.iter().copied().chain(iter::repeat(Sizing::LINE));
    for (span, sizing) in text.spans.iter().zip(sizings) {
        let start = end;
        end += span.len;
        let within = start.max(row.start)..end.min(row.end);
        let Some(letters) = text.text.get(within.clone()).filter(|_| !within.is_empty()) else {
            continue;
        };
        let drawn = drawings
            .iter()
            .filter(|sized| within.contains(&sized.drawn.at))
            .count();
        if letters.chars().count() <= drawn {
            continue;
        }
        let (face, font_size) = sized(faces, sizing, line_height);
        let [_, _, win_ascent, win_descent] = face.metrics;
        let (above, below) = (font_size * win_ascent, font_size * win_descent);
        went = Some(went.map_or((above, below), |(high, low)| {
            (high.max(above), low.max(below))
        }));
    }
    went
}

/// The rows of `text` within `range`, between its line breaks, shaped
/// at `font_size` in `runs`, their letters as much wider as `stretches`
/// say, for how they're stretched and how big they are, then set apart as `spacings` say, and the spaces of its drawings as
/// wide as `widths` say.
fn shape_rows(
    text: &Text,
    range: Range<usize>,
    (font_size, runs): (Pixels, &[TextRun]),
    (stretches, spacings): (&Stretches, &[(usize, f32)]),
    widths: &[(usize, f32)],
    text_system: &WindowTextSystem,
) -> Vec<Rc<WrappedLine>> {
    let mut from = range.start;
    let shaped = text_system.shape_text(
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
                    let row = stretched(row, at, stretches);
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

/// Where a line's text's letters are stretched, in bytes, and how many
/// times wider they are.
type Stretches = [(Range<usize>, f32)];

/// Where `text`'s spans that are stretched are, in bytes, and how many
/// times wider they are, and as many times again as each one's of `sizes`,
/// if they're given; none if none are.
fn stretches(text: &Text, sizes: impl IntoIterator<Item = f32>) -> Vec<(Range<usize>, f32)> {
    let mut end = 0;
    let sizes = sizes.into_iter().chain(iter::repeat(1.0));
    text.spans
        .iter()
        .zip(sizes)
        .filter_map(|(span, size)| {
            let start = end;
            end += span.len;
            let stretch = span.look.map_or(1.0, |look| look.turn.stretch) * size;
            (stretch != 1.0).then_some((start..end, stretch))
        })
        .collect()
}

/// Where `text`'s spans are wider than they're shaped, in bytes, and how
/// many times: as they're stretched, and as many times again as each, as
/// `sizings` size it in `faces`, is bigger than its line's letters,
/// `line_height` pixels tall at `font_size`.
fn advances(
    text: &Text,
    (faces, sizings): (&[Face], &[Sizing]),
    (line_height, font_size): (f32, f32),
) -> Vec<(Range<usize>, f32)> {
    let bigger = sizings
        .iter()
        .map(|&sizing| sized(faces, sizing, line_height).1 / font_size);
    stretches(text, bigger)
}

/// How many times wider `stretches` make what's at `at`.
fn stretch_at(stretches: &Stretches, at: usize) -> f32 {
    stretches
        .iter()
        .find(|(span, _)| span.contains(&at))
        .map_or(1.0, |&(_, stretch)| stretch)
}

/// `line` with its letters in stretched spans as many times wider as they
/// are, as libass stretches them: each glyph as much further on as those
/// before it are wider, and the line as much wider as all of them are. Its
/// text starts `from` bytes into its line's, which `stretches` are of.
fn stretched(mut line: WrappedLine, from: usize, stretches: &Stretches) -> WrappedLine {
    let row = from..from + line.text.len();
    if !stretches
        .iter()
        .any(|(span, _)| span.start < row.end && row.start < span.end)
    {
        return line;
    }
    let layout = &line.unwrapped_layout;
    // Where the glyph before was, and is now, and how stretched it is.
    let (mut was, mut now, mut stretch) = (0.0, 0.0, 1.0);
    let mut runs = Vec::with_capacity(layout.runs.len());
    for run in &layout.runs {
        let mut glyphs = Vec::with_capacity(run.glyphs.len());
        for glyph in &run.glyphs {
            let x = f32::from(glyph.position.x);
            now += (x - was) * stretch;
            was = x;
            stretch = stretch_at(stretches, from + glyph.index);
            glyphs.push(ShapedGlyph {
                position: point(px(now), glyph.position.y),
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
        width: px(now + (f32::from(layout.width) - was) * stretch).max(px(0.0)),
        ascent: layout.ascent,
        descent: layout.descent,
        runs,
        len: layout.len,
    };
    let layout = WrappedLineLayout {
        unwrapped_layout: Arc::new(unwrapped),
        wrap_boundaries: line.wrap_boundaries.clone(),
        wrap_width: line.wrap_width,
    };
    let wrapped: &mut Arc<WrappedLineLayout> = &mut line;
    *wrapped = Arc::new(layout);
    line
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
        Wrap::Full | Wrap::Never => filled_from_top(words, width),
        Wrap::Even => evened(words, filled_from_top(words, width), false),
        Wrap::EvenBelow => evened(words, filled_from_bottom(words, width), true),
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
/// from the top; a word wider than that is a row of its own.
fn filled_from_top(words: &[Word], width: f32) -> Vec<Range<usize>> {
    let mut rows = Vec::new();
    let mut start = 0;
    for at in 1..words.len() {
        if words[at].right - words[start].left > width {
            rows.push(start..at);
            start = at;
        }
    }
    rows.push(start..words.len());
    rows
}

/// Which of `words` each row has, as many to a row as fit across `width`
/// from the bottom; a word wider than that is a row of its own.
fn filled_from_bottom(words: &[Word], width: f32) -> Vec<Range<usize>> {
    let mut rows = Vec::new();
    let mut end = words.len();
    for at in (0..end.saturating_sub(1)).rev() {
        if words[end - 1].right - words[at].left > width {
            rows.push(at + 1..end);
            end = at + 1;
        }
    }
    rows.push(0..end);
    rows.reverse();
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

/// Some of `text`'s letters cut out its outline drawn as one shape
/// (`cut_of`).
fn cuts_out(text: &Text) -> bool {
    text.spans.iter().any(|span| {
        let look = span.look.unwrap_or(PLAIN);
        [true, false]
            .into_iter()
            .any(|first| cut_of(&look, first) & 0xff > 0)
    })
}

/// Part of a row of it is sung, and part not.
fn swept(singing: Singing) -> bool {
    singing.part > 0.0 && singing.part < 1.0
}

/// The font each of a line's spans, by its index, is in.
type FontOf<'a> = dyn Fn(usize) -> &'a Font + 'a;

/// A run for each span of `text` within `range`, in the font `font_of`
/// gives the span, by its index, and the color of its look `color` picks,
/// carried as `ycbcr` says, kerned as its script says and without
/// ligatures where its letters are spaced apart.
fn runs<'a>(
    text: &Text,
    range: Range<usize>,
    (font_of, ycbcr): (&FontOf<'a>, Option<(YCbCr, YCbCr)>),
    color: Color,
) -> Vec<TextRun> {
    let kerned = text.styled.as_ref().is_some_and(|styled| styled.kerning);
    let mut end = 0;
    text.spans
        .iter()
        .enumerate()
        .filter_map(|(at, span)| {
            let start = end;
            end += span.len;
            let len = end.min(range.end).saturating_sub(start.max(range.start));
            (len > 0).then_some((span, font_of(at), len, start >= range.start))
        })
        .map(|(span, font, len, first)| TextRun {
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
    follow_up(lines, place);
    std::mem::swap(&mut places.now, &mut places.before);
    places.now.clear();
    let mut used = Vec::with_capacity(lines.len());
    for layer in lines.chunk_by_mut(|a, b| a.styled.layer == b.styled.layer) {
        used.clear();
        collide(layer, &places.before, &mut used, &mut places.now);
    }
}

/// Lines placed by `\pos` or `\move` that reach down under the controls,
/// or into where the bottom lines were before they moved up out of their
/// way, moved up as far as those did, the most any did: a karaoke
/// template's effects stay on its line's syllables. None move if no
/// bottom line did.
fn follow_up(lines: &mut [Line], place: &TextPlace) {
    let Some(controls) = place.controls_top else {
        return;
    };
    let (mut lift, mut from) = (0.0_f32, f32::from(controls));
    for line in lines.iter() {
        let by = lifted_by(line, place);
        // A line scrolled up or down isn't placed by its margin.
        let scrolled = line
            .styled
            .scroll
            .as_deref()
            .is_some_and(|scroll| !scroll.direction.is_across());
        if by > 0.0 && !scrolled {
            lift = lift.max(by);
            from = from.min(line.origin.1 + by);
        }
    }
    for line in lines.iter_mut() {
        if line.styled.position.is_some() && line.area().bottom > from {
            line.origin.1 -= lift;
        }
    }
}

/// How far a line at the bottom, placed by its alignment and margins, is
/// moved up out of the way of the controls: a quarter of its font size
/// above them, if it'd be any closer; none for any other.
fn lifted_by(line: &Line, place: &TextPlace) -> f32 {
    let Some(controls) = place.controls_top else {
        return 0.0;
    };
    if line.styled.position.is_some() || row(line) != 0 {
        return 0.0;
    }
    let bottom = f32::from(place.visible.bottom()) - line.styled.margins[2] * line.scale.1;
    (bottom - (f32::from(controls) - line.font_size * ABOVE_CONTROLS)).max(0.0)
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
        (None, 0) => top + height - margin_vertical * down - lifted_by(line, place) - tall,
        (None, 1) => top + (height - tall) / 2.0,
        (None, _) => top + margin_vertical * down,
    };
    (x, y)
}

impl Line<'_> {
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
        .zip(&parts)
        .flat_map(|(wrapped, part)| rule_bounds(wrapped, part, line))
        .collect();
    let mut marks = Vec::new();
    if line.styled.border_style == BorderStyle::Back {
        marks.extend(back(line, &parts).map(|(bounds, color)| fill(bounds, color)));
    }
    // Its shadow, outline, fill and sweeps, of each of `pieces`.
    let layers = |pieces: &[Piece]| -> [Vec<TextMark>; 4] {
        let [shadows, outlines] = if line.styled.border_style == BorderStyle::Box {
            box_marks(line, &parts, pieces)
        } else if as_shapes {
            shapes(line, pieces, &ruled, &placed)
        } else {
            copies(line, pieces, &ruled, &placed)
        };
        let mut fills = Vec::new();
        layer(pieces, None, &mut fills, |piece, marks| {
            marks.push(piece.row(line, &piece.rows.fill, (0.0, 0.0)));
        });
        drawings_layer(line, (pieces, &placed), None, &mut fills, |_, drawn| {
            let color = fill_of(&drawn.look, drawn.first);
            vec![drawn_mark(line, drawn, (0.0, 0.0), color)]
        });
        layer(pieces, None, &mut fills, |piece, marks| {
            marks.extend(
                piece
                    .ruled(&ruled)
                    .map(|&(bounds, run)| fill(bounds, fill_of(&run.look, run.first))),
            );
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

/// Glyphs of a line drawn together, and what's drawn with them: a part of
/// it, or a run of one whose glyphs are turned, slanted or stretched.
struct Piece<'a> {
    rows: Rows,
    /// The left of where its rows are lined up, their top, and how wide
    /// they're lined up across, and how.
    from: (f32, f32, f32),
    align: TextAlign,
    /// Its runs of glyphs, of one part.
    runs: &'a [Run],
    turning: Turning,
    /// Where it's turned about, and the left, top and baseline of its row.
    pivot: (f32, f32),
    row: [f32; 3],
    /// How far below where gpui puts its rows' baseline they're drawn.
    lowered: f32,
}

/// The rows of a piece of a line: in their fill colors, and in their
/// outline and shadow colors, their fills for karaoke sweeps and what
/// they cut out of its outline, if its line has them.
struct Rows {
    fill: Rc<WrappedLine>,
    outline: Option<Rc<WrappedLine>>,
    shadow: Option<Rc<WrappedLine>>,
    sung: Option<Rc<WrappedLine>>,
    cut: Option<Rc<WrappedLine>>,
}

/// How a piece of a line is drawn: as it's laid out, through a projection,
/// or not at all, being behind where it's seen from.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Turning {
    Flat,
    Through(Projection),
    Behind,
}

impl Piece<'_> {
    /// A row of it shaped as `wrapped`, `offset` from where it goes.
    fn row(&self, line: &Line, wrapped: &Rc<WrappedLine>, (dx, dy): (f32, f32)) -> TextMark {
        let line_height = px(line.line_height);
        let (x, top, width) = self.from;
        TextMark::Line {
            line: wrapped.clone(),
            area: Bounds {
                origin: point(px(x + dx), px(top + dy)),
                size: size(px(width), wrapped.size(line_height).height),
            },
            line_height,
            align: self.align,
            lowered: px(self.lowered),
        }
    }

    /// Whether the `glyph`th glyph of the `part`th part is in it.
    fn has(&self, part: usize, glyph: usize) -> bool {
        self.runs
            .iter()
            .any(|run| run.part == part && (run.glyphs[0]..run.glyphs[1]).contains(&glyph))
    }

    /// Those of `placed` drawn in it.
    fn placed<'b>(&self, placed: &'b [Placed]) -> impl Iterator<Item = &'b Placed> {
        placed
            .iter()
            .filter(move |drawn| self.has(drawn.part, drawn.glyph))
    }

    /// Those of `ruled` under or through its runs.
    fn ruled<'b>(
        &self,
        ruled: &'b [(Bounds<Pixels>, Run)],
    ) -> impl Iterator<Item = &'b (Bounds<Pixels>, Run)> {
        ruled.iter().filter(move |(_, run)| self.runs.contains(run))
    }

    /// How `drawn`, in it, is drawn: as it is, if it's turned, but slanted
    /// from the drawing's own top, as libass slants it.
    fn drawn(&self, line: &Line, drawn: &Placed) -> Turning {
        match (self.turning, self.runs) {
            (Turning::Through(_), [run]) => {
                let [left, _, baseline] = self.row;
                projection(line, [left, drawn.top, baseline], run, self.pivot)
                    .map_or(Turning::Behind, Turning::Through)
            }
            (turning, _) => turning,
        }
    }

    /// How far from where it's drawn its shadow is drawn, `around` that:
    /// `line`'s shadow off, unless that's drawn through its projection.
    fn shadowed(&self, line: &Line, (dx, dy): (f32, f32)) -> (f32, f32) {
        match self.turning {
            Turning::Through(_) => (dx, dy),
            Turning::Flat | Turning::Behind => (dx + line.shadow[0], dy + line.shadow[1]),
        }
    }
}

/// The marks `of` makes for each of `pieces` added to `marks`: as they are
/// for one drawn flat, through its projection for a turned one, and moved
/// `shadow` pixels off after it, if it's a shadow; none for one behind.
fn layer(
    pieces: &[Piece],
    shadow: Option<[f32; 2]>,
    marks: &mut Vec<TextMark>,
    mut of: impl FnMut(&Piece, &mut Vec<TextMark>),
) {
    for piece in pieces {
        match piece.turning {
            Turning::Flat => of(piece, marks),
            Turning::Through(_) => {
                let mut turned = Vec::new();
                of(piece, &mut turned);
                turned_as(piece.turning, shadow, turned, marks);
            }
            Turning::Behind => {}
        }
    }
}

/// The marks `of` makes for each drawing of `placed` in each of `pieces`
/// added to `marks`, as `layer` adds them, but each through its own
/// projection in a turned piece, slanted from its own top as libass
/// slants it.
fn drawings_layer(
    line: &Line,
    (pieces, placed): (&[Piece], &[Placed]),
    shadow: Option<[f32; 2]>,
    marks: &mut Vec<TextMark>,
    mut of: impl FnMut(&Piece, &Placed) -> Vec<TextMark>,
) {
    for piece in pieces {
        for drawn in piece.placed(placed) {
            turned_as(piece.drawn(line, drawn), shadow, of(piece, drawn), marks);
        }
    }
}

/// `turned` added to `marks`, drawn as `turning` says: as they are,
/// through its projection, moved `shadow` pixels off after it if they're
/// a shadow, or not at all.
fn turned_as(
    turning: Turning,
    shadow: Option<[f32; 2]>,
    turned: Vec<TextMark>,
    marks: &mut Vec<TextMark>,
) {
    match turning {
        Turning::Flat => marks.extend(turned),
        Turning::Through(projection) if !turned.is_empty() => {
            marks.push(TextMark::Transformed {
                projection: shadow.map_or(projection, |by| moved(projection, by)),
                marks: turned,
            });
        }
        Turning::Through(_) | Turning::Behind => {}
    }
}

/// `projection`, then moved `by` across and down.
fn moved(mut projection: Projection, [dx, dy]: [f32; 2]) -> Projection {
    let [across, down, w] = &mut projection.matrix;
    for (at, w) in w.iter().enumerate() {
        across[at] += dx * w;
        down[at] += dy * w;
    }
    projection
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

/// The pieces `line`, laid out in `parts`, is drawn in: each part, or if
/// any of its glyphs are turned, slanted, stretched, blurred, or in another
/// font or size, each run of each, through its projection if it's turned,
/// at its own size if it's sized.
fn pieces<'a>(line: &Line, parts: &'a [Part]) -> Vec<Piece<'a>> {
    let sized = line.is_sized();
    let apart = sized
        || parts
            .iter()
            .flat_map(|part| &part.runs)
            .any(|run| run.look.turn != Turn::NONE || blur_of(line, &run.look).is_some());
    let rows = |at: usize, glyphs: Option<([usize; 2], Option<[Pixels; 3]>)>| {
        let row = |rows: &[Rc<WrappedLine>]| {
            rows.get(at).map(|row| match glyphs {
                Some((glyphs, drawn_as)) => only(row, glyphs, drawn_as).0,
                None => Rc::clone(row),
            })
        };
        Some(Rows {
            fill: row(&line.fills)?,
            outline: row(&line.outlines),
            shadow: row(&line.shadows),
            sung: row(&line.sung),
            cut: row(&line.cuts),
        })
    };
    let alignment = align(line.styled.alignment);
    if !apart {
        return parts
            .iter()
            .enumerate()
            .filter_map(|(at, part)| {
                Some(Piece {
                    rows: rows(at, None)?,
                    from: (line.origin.0, part.top, line.wrap_width),
                    align: alignment,
                    runs: &part.runs,
                    turning: Turning::Flat,
                    pivot: (0.0, 0.0),
                    row: [0.0; 3],
                    lowered: line.lowered,
                })
            })
            .collect();
    }
    let pivot = pivot(line);
    let mut pieces = Vec::new();
    for (at, part) in parts.iter().enumerate() {
        for run in &part.runs {
            let (drawn_as, lowered) = if sized {
                let (metrics, lowered) = line.drawn_as(run.sizing);
                (Some(metrics), lowered)
            } else {
                (None, line.lowered)
            };
            let (Some(rows), Some(fill), Some(&(left, _))) = (
                rows(at, Some((run.glyphs, drawn_as))),
                line.fills.get(at),
                part.rows.get(run.row),
            ) else {
                continue;
            };
            let (_, first) = only(fill, [run.glyphs[0], run.glyphs[0]], None);
            let top = part.top + run.row as f32 * line.line_height;
            let row = [left, top, top + line.ascent];
            let turning = if run.look.turn == Turn::NONE {
                Turning::Flat
            } else {
                projection(line, row, run, pivot).map_or(Turning::Behind, Turning::Through)
            };
            pieces.push(Piece {
                rows,
                from: (left + run.start - first, top, run.end - run.start),
                align: TextAlign::Left,
                runs: std::slice::from_ref(run),
                turning,
                pivot,
                row,
                lowered,
            });
        }
    }
    pieces
}

/// `row` with only its glyphs from the `first`th to before the `end`th,
/// in order, drawn as one row, at the font size and with the ascent and
/// descent of `drawn_as` if it's given, and how far across its layout the
/// first is, or its width if it's past its glyphs.
fn only(
    row: &WrappedLine,
    [first, end]: [usize; 2],
    drawn_as: Option<[Pixels; 3]>,
) -> (Rc<WrappedLine>, f32) {
    let layout = &row.unwrapped_layout;
    let mut glyph = 0;
    let mut start = None;
    let runs = layout
        .runs
        .iter()
        .map(|run| {
            let from = glyph;
            glyph += run.glyphs.len();
            let kept = first.clamp(from, glyph) - from..end.clamp(from, glyph) - from;
            if start.is_none() {
                start = run.glyphs.get(first.wrapping_sub(from));
            }
            ShapedRun {
                font_id: run.font_id,
                glyphs: run.glyphs[kept].to_vec(),
            }
        })
        .filter(|run| !run.glyphs.is_empty())
        .collect();
    let start = start.map_or(f32::from(layout.width), |glyph| f32::from(glyph.position.x));
    let [font_size, ascent, descent] =
        drawn_as.unwrap_or([layout.font_size, layout.ascent, layout.descent]);
    let unwrapped = LineLayout {
        font_size,
        width: layout.width,
        ascent,
        descent,
        runs,
        len: layout.len,
    };
    let mut only = row.clone();
    let wrapped: &mut Arc<WrappedLineLayout> = &mut only;
    *wrapped = Arc::new(WrappedLineLayout {
        unwrapped_layout: Arc::new(unwrapped),
        wrap_boundaries: Default::default(),
        wrap_width: None,
    });
    (Rc::new(only), start)
}

/// Where `line` is turned about: its `\org` on the picture, else its
/// alignment's point on its text, as libass turns it.
fn pivot(line: &Line) -> (f32, f32) {
    line.about.unwrap_or_else(|| {
        let (x, y) = line.origin;
        let (left, right) = line.extent;
        let across = match align(line.styled.alignment) {
            TextAlign::Left => x + left,
            TextAlign::Center => x + (left + right) / 2.0,
            TextAlign::Right => x + right,
        };
        let down = match row(line) {
            0 => y + line.height,
            1 => y + line.height / 2.0,
            _ => y,
        };
        (across, down)
    })
}

/// How far from the eye libass sees a line from, in its script's units
/// down: 20000 of its 64ths of a pixel.
const EYE: f32 = 20000.0 / 64.0;

/// What `run` of `line` is drawn through, turned about `pivot`, as libass
/// draws it: slanted from `top`, its letters' or a drawing's, and its own
/// left, its row's `left` on, as its letters are stretched; turned about
/// its z axis, then x, then y; seen from `EYE` away; its letters stretched
/// as they are. Turned about as far from `pivot` as its shadow is, as
/// libass turns it. Nothing in front of a sixteenth of how far its middle,
/// on its `baseline`, is from the eye shows, and none of it if that's
/// behind.
fn projection(
    line: &Line,
    [left, top, baseline]: [f32; 3],
    run: &Run,
    pivot: (f32, f32),
) -> Option<Projection> {
    let Turn {
        angles,
        slant: [across, down],
        stretch,
    } = run.look.turn;
    let [x, y, z] = angles.map(|degrees| f64::from(degrees).to_radians());
    let (sx, cx) = (-x.sin(), x.cos());
    let (sy, cy) = (y.sin(), y.cos());
    let (sz, cz) = (-z.sin(), z.cos());
    let (slant_x, slant_y) = (
        f64::from(across) * f64::from(stretch),
        f64::from(down) / f64::from(stretch),
    );
    let (px, py) = (
        f64::from(pivot.0 - line.shadow[0]),
        f64::from(pivot.1 - line.shadow[1]),
    );
    let (x0, top) = (f64::from(left + run.start), f64::from(top));
    // Across and down from the pivot, slanted, as rows of a matrix of
    // (x, y, 1).
    let x1 = [1.0, slant_x, -px - slant_x * top];
    let y1 = [slant_y, 1.0, -py - slant_y * x0];
    let x2: [f64; 3] = std::array::from_fn(|at| x1[at] * cz - y1[at] * sz);
    let y2: [f64; 3] = std::array::from_fn(|at| x1[at] * sz + y1[at] * cz);
    let y3 = y2.map(|v| v * cx);
    let z3 = y2.map(|v| v * sx);
    let x4: [f64; 3] = std::array::from_fn(|at| x2[at] * cy - z3[at] * sy);
    let z4: [f64; 3] = std::array::from_fn(|at| x2[at] * sy + z3[at] * cy);
    let eye = f64::from(EYE * line.scale.1);
    let w: [f64; 3] = std::array::from_fn(|at| z4[at] / eye + if at == 2 { 1.0 } else { 0.0 });
    let row = |of: [f64; 3], from: f64| -> [f32; 3] {
        std::array::from_fn(|at| (from * w[at] + of[at]) as f32)
    };
    let matrix = [row(x4, px), row(y3, py), w.map(|v| v as f32)];
    let middle = [left + (run.start + run.end) / 2.0, baseline];
    let [g, h, i] = matrix[2];
    let seen = g * middle[0] + h * middle[1] + i;
    (seen > 0.0).then_some(Projection {
        matrix,
        floor: seen / 16.0,
        stretch,
    })
}

/// `line`'s shadow and outline, apart, as copies of its text, rules and
/// drawings (`placed`), as gpui draws them, piece by piece: its outline in rings
/// around them, its shadow `line.shadow` off, around them too where it's
/// opaque, once where it's see-through so it doesn't darken where copies
/// would overlap.
fn copies(
    line: &Line,
    pieces: &[Piece],
    ruled: &[(Bounds<Pixels>, Run)],
    placed: &[Placed],
) -> [Vec<TextMark>; 2] {
    let fill = |bounds, color| background(line, bounds, color);
    let (mut shadows, mut outlines) = (Vec::new(), Vec::new());
    let shadow = Some(line.shadow);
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
    layer(pieces, shadow, &mut shadows, |piece, marks| {
        if let Some(shadow) = &piece.rows.shadow {
            for &offset in &around {
                marks.push(piece.row(line, shadow, piece.shadowed(line, offset)));
            }
        }
    });
    if !line.shadows.is_empty() {
        drawings_layer(
            line,
            (pieces, placed),
            shadow,
            &mut shadows,
            |piece, drawn| {
                around
                    .iter()
                    .map(|&offset| {
                        drawn_mark(line, drawn, piece.shadowed(line, offset), drawn.look.shadow)
                    })
                    .collect()
            },
        );
        let grown = if opaque { line.outline } else { [0.0; 2] };
        layer(pieces, shadow, &mut shadows, |piece, marks| {
            let (dx, dy) = piece.shadowed(line, (0.0, 0.0));
            marks.extend(piece.ruled(ruled).map(|&(bounds, run)| {
                fill(grow(bounds, grown) + point(px(dx), px(dy)), run.look.shadow)
            }));
        });
    }
    layer(pieces, None, &mut outlines, |piece, marks| {
        if let Some(outline) = &piece.rows.outline {
            marks.extend(ring.iter().map(|&offset| piece.row(line, outline, offset)));
        }
    });
    if !line.outlines.is_empty() {
        drawings_layer(line, (pieces, placed), None, &mut outlines, |_, drawn| {
            let color = outline_of(&drawn.look, drawn.first);
            ring.iter()
                .map(|&offset| drawn_mark(line, drawn, offset, color))
                .collect()
        });
    }
    if outlined {
        layer(pieces, None, &mut outlines, |piece, marks| {
            marks.extend(piece.ruled(ruled).map(|&(bounds, run)| {
                fill(grow(bounds, line.outline), outline_of(&run.look, run.first))
            }));
        });
    }
    [shadows, outlines]
}

/// `line`'s shadow and outline, each one shape: its shadow, of its
/// outlined letters, rules and drawings (`placed`), `line.shadow` off; its
/// outline, around them, cut out under them where they're filled with a
/// color that isn't opaque (`cut_of`); each piece by piece.
fn shapes(
    line: &Line,
    pieces: &[Piece],
    ruled: &[(Bounds<Pixels>, Run)],
    placed: &[Placed],
) -> [Vec<TextMark>; 2] {
    type Rowed = fn(&Rows) -> Option<&Rc<WrappedLine>>;
    let all =
        |shadow: Option<[f32; 2]>,
         rows: Rowed,
         rule: &dyn Fn(Run) -> u32,
         drawing: &dyn Fn(&Placed) -> u32| {
            let off = |piece: &Piece| match shadow {
                Some(_) => piece.shadowed(line, (0.0, 0.0)),
                None => (0.0, 0.0),
            };
            let mut marks = Vec::new();
            layer(pieces, shadow, &mut marks, |piece, marks| {
                marks.extend(rows(&piece.rows).map(|row| piece.row(line, row, off(piece))));
            });
            layer(pieces, shadow, &mut marks, |piece, marks| {
                let (dx, dy) = off(piece);
                marks.extend(piece.ruled(ruled).map(|&(bounds, run)| {
                    background(line, bounds + point(px(dx), px(dy)), rule(run))
                }));
            });
            drawings_layer(
                line,
                (pieces, placed),
                shadow,
                &mut marks,
                |piece, drawn| vec![drawn_mark(line, drawn, off(piece), drawing(drawn))],
            );
            marks
        };
    let (mut shadows, mut outlines) = (Vec::new(), Vec::new());
    if !line.shadows.is_empty() {
        shadows.push(TextMark::Shape {
            marks: all(
                Some(line.shadow),
                |rows| rows.shadow.as_ref(),
                &|run| run.look.shadow,
                &|drawn| drawn.look.shadow,
            ),
            grown: line.outline,
            cut: Vec::new(),
        });
    }
    if line.outline.iter().any(|&width| width > 0.0) {
        outlines.push(TextMark::Shape {
            marks: all(
                None,
                |rows| rows.outline.as_ref(),
                &|run| outline_of(&run.look, run.first),
                &|drawn| outline_of(&drawn.look, drawn.first),
            ),
            grown: line.outline,
            cut: if line.cuts.is_empty() {
                Vec::new()
            } else {
                all(
                    None,
                    |rows| rows.cut.as_ref(),
                    &|run| cut_of(&run.look, run.first),
                    &|drawn| cut_of(&drawn.look, drawn.first),
                )
            },
        });
    }
    [shadows, outlines]
}

/// Where `line`'s karaoke sweeps are part way through, piece by piece: as
/// far across each sweeping run's first row as it's sung, and a line up and
/// down past it for what letters go over, its letters, underlines and
/// strikethroughs (of those `ruled`) and drawings (of those `placed`) in
/// their fills. `parts` are where its pieces' runs are.
fn sweeps(
    line: &Line,
    parts: &[Part],
    pieces: &[Piece],
    (ruled, placed): (&[(Bounds<Pixels>, Run)], &[Placed]),
) -> Vec<TextMark> {
    let height = line.line_height;
    let mut marks = Vec::new();
    layer(pieces, None, &mut marks, |piece, marks| {
        let Some(sung) = &piece.rows.sung else {
            return;
        };
        for run in piece.runs {
            let Some(singing) = run.look.singing().filter(|&singing| swept(singing)) else {
                continue;
            };
            let Some(part) = parts.get(run.part) else {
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
            let mut sung = vec![piece.row(line, sung, (0.0, 0.0))];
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
                        drawn.part == run.part
                            && (run.glyphs[0]..run.glyphs[1]).contains(&drawn.glyph)
                    })
                    .map(|drawn| drawn_mark(line, drawn, (0.0, 0.0), drawn.look.fill)),
            );
            marks.push(TextMark::Clipped {
                bounds,
                inverse: false,
                marks: sung,
            });
        }
    });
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
        .enumerate()
        .map(|(index, ((fill, &start), &(drop, tall)))| {
            let row = (y, y + tall);
            y += tall;
            let rows = rows(fill, x, line.wrap_width, align);
            let runs = glyph_runs((index, fill), (line, start), &rows);
            Part {
                top: row.0 + drop,
                row,
                rows,
                runs,
            }
        })
        .collect()
}

/// A drawing of a line where it's drawn: its edges, around them, its top
/// as libass slants it, how its span looks, whether that starts in its
/// row, which of the line's parts that is, and which of the part's glyphs,
/// in order, is its space.
struct Placed {
    edges: Arc<[Edge]>,
    bounds: Bounds<Pixels>,
    top: f32,
    look: Look,
    first: bool,
    part: usize,
    glyph: usize,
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
            let glyph = fill
                .unwrapped_layout
                .runs
                .iter()
                .flat_map(|run| &run.glyphs)
                .position(|glyph| glyph.index >= at - start)?;
            Some(Placed {
                edges: edges.into(),
                bounds,
                top: baseline - sized.above,
                look,
                first,
                part: index,
                glyph,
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

/// The shadows and boxes of a line of BorderStyle 3, apart, laid out in
/// `parts`, piece by piece: through a turned piece's
/// projection, each shadow its own shadow off after it.
fn box_marks(line: &Line, parts: &[Part], pieces: &[Piece]) -> [Vec<TextMark>; 2] {
    let boxes = boxes(line, parts);
    let (across, down) = line.borders;
    let ours = |piece: &Piece, run: &Run| piece.has(run.part, run.glyphs[0]);
    let (mut shadows, mut outlines) = (Vec::new(), Vec::new());
    for piece in pieces {
        for &(bounds, run) in boxes.iter().filter(|(_, run)| ours(piece, run)) {
            let [dx, dy] = run.look.shadow_offset;
            if [dx, dy] == [0.0; 2] {
                continue;
            }
            let (dx, dy) = (dx * across, dy * down);
            let shadow = |bounds| background(line, bounds, run.look.shadow);
            match piece.turning {
                Turning::Flat => shadows.push(shadow(bounds + point(px(dx), px(dy)))),
                Turning::Through(projection) => shadows.push(TextMark::Transformed {
                    projection: moved(projection, [dx, dy]),
                    marks: vec![shadow(bounds)],
                }),
                Turning::Behind => {}
            }
        }
    }
    layer(pieces, None, &mut outlines, |piece, marks| {
        marks.extend(
            boxes
                .iter()
                .filter(|(_, run)| ours(piece, run))
                .map(|&(bounds, run)| background(line, bounds, outline_of(&run.look, run.first))),
        );
    });
    [shadows, outlines]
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

/// Glyphs in a row of a part that look the same: the part and row, which
/// of the part's glyphs they are, in order, from the first to past the
/// last, where the first is in the part's text, in bytes, where they start
/// and end from its left, how they look and are sized, and whether their
/// span starts in the part.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    part: usize,
    row: usize,
    glyphs: [usize; 2],
    at: usize,
    start: f32,
    end: f32,
    look: Look,
    sizing: Sizing,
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
/// reach out above and below. Each glyph's box is as tall as its letters
/// are big, from its face's win ascent above the baseline, and, as in
/// VSFilter, it and how far out it reaches are as much bigger again as its
/// line's letters are scaled, and as much wider again as they're
/// stretched, from where it starts and from its top.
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
        for glyph in glyphs((at, fill), (line, start), &part.rows) {
            let look = glyph.look;
            if look.outline_width == [0.0; 2] && look.shadow_offset == [0.0; 2] {
                continue;
            }
            let Some(&(left, _)) = part.rows.get(glyph.row) else {
                continue;
            };
            let [beside, pad] = look.outline_width;
            let stretch = look.turn.stretch;
            let (beside, pad) = (
                (beside * across * scale * stretch).max(1.0),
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
                // As high as its face's win ascent at its size, as tall as
                // its size.
                None => {
                    let (face, font_size) = line.sized(glyph.sizing);
                    let top = top + (line.ascent - font_size * face.metrics[2]);
                    (
                        x + (glyph.end - glyph.start) * scale * stretch,
                        top,
                        top + line.line_height * glyph.sizing.scale * scale,
                    )
                }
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

/// The runs of glyphs in each of the `rows` of a part of `line`, the
/// `index`th, that look and are sized the same, the part from `start` in
/// its text.
fn glyph_runs(
    (index, part): (usize, &WrappedLine),
    (line, start): (&Line, usize),
    rows: &[(f32, f32)],
) -> Vec<Run> {
    let mut runs = glyphs((index, part), (line, start), rows);
    runs.dedup_by(|glyph, run| {
        let alike = (run.row, run.look, run.sizing, run.first)
            == (glyph.row, glyph.look, glyph.sizing, glyph.first);
        if alike {
            run.end = glyph.end;
            run.glyphs[1] = glyph.glyphs[1];
        }
        alike
    });
    runs
}

/// Each glyph of a part of `line`, the `index`th, from `start` in its
/// text, as a run of its own: its row, where it starts and ends in it, how
/// its span looks and is sized, and whether that starts in the part.
fn glyphs(
    (index, part): (usize, &WrappedLine),
    (line, start): (&Line, usize),
    rows: &[(f32, f32)],
) -> Vec<Run> {
    let layout = &part.unwrapped_layout;
    let count = layout.runs.iter().map(|run| run.glyphs.len()).sum();
    let mut glyphs: Vec<Run> = Vec::with_capacity(count);
    let mut boundaries = part.wrap_boundaries().iter().peekable();
    let (mut row, mut row_start) = (0, 0.0);
    let sizings = line
        .sizings
        .iter()
        .copied()
        .chain(iter::repeat(Sizing::LINE));
    let mut spans = line
        .text
        .spans
        .iter()
        .zip(sizings)
        .scan(0, |end, (span, sizing)| {
            let first = *end >= start;
            *end += span.len;
            Some((*end, span.look.unwrap_or(PLAIN), sizing, first))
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
            while span.is_some_and(|(end, ..)| end <= start + glyph.index) {
                span = spans.next();
            }
            let (look, sizing, first) = span
                .map_or((PLAIN, Sizing::LINE, true), |(_, look, sizing, first)| {
                    (look, sizing, first)
                });
            let x = f32::from(glyph.position.x) - row_start;
            let order = glyphs.len();
            glyphs.push(Run {
                part: index,
                row,
                glyphs: [order, order + 1],
                at: glyph.index,
                start: x,
                end: rows.get(row).map_or(x, |&(_, width)| width.max(x)),
                look,
                sizing,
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
/// the runs of its glyphs that have them, centred on their font's
/// underline and halfway up its x-height at their size, as thick as its
/// underline; and how each run looks.
fn rule_bounds(wrapped: &WrappedLine, part: &Part, line: &Line) -> Vec<(Bounds<Pixels>, Run)> {
    // Where gpui puts its baseline, or, its runs each drawn on it at their
    // own size, its line's.
    let baseline = if line.is_sized() {
        line.ascent
    } else {
        let layout = &wrapped.unwrapped_layout;
        let (ascent, descent) = (f32::from(layout.ascent), f32::from(layout.descent));
        (line.line_height - ascent - descent) / 2.0 + ascent + line.lowered
    };
    let mut bounds = Vec::new();
    for run in &part.runs {
        let Some(&(left, _)) = part.rows.get(run.row) else {
            continue;
        };
        let (face, font_size) = line.sized(run.sizing);
        let Rules {
            underline,
            strikeout,
            thickness,
        } = face.rules.at(font_size);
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
