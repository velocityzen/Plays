//! Lines of an ASS or SSA track laid out as its script has them: in its
//! fonts, sizes and colors, at their alignments within their margins or
//! where `\pos` puts them, with outlines, shadows or boxes as wide as it
//! says, all at the size the picture shows the script's canvas at, outlines
//! and shadows across and down in the units its header says. Lines
//! placed by their alignment stack, the first nearest its edge, and go in
//! the part of the picture that shows; those placed by `\pos` go where it
//! says on the picture, wherever it is. A clipped line shows only within
//! its rectangle on the picture, or only outside it. Lines wrap at
//! spaces as their scripts say, into rows as even as they go or as full.
//! They're drawn by layer, then in the order they're in their track, and
//! on one layer those placed by their alignments are moved out of each
//! other's way where they'd overlap, as libass moves them, and keep their
//! places while they show.

use std::f32::consts::TAU;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    Bounds, Font, FontStyle, FontWeight, Hsla, Pixels, SharedString, TextAlign, TextRun, Window,
    WrappedLine, point, px, rgba, size,
};

use crate::cue::{Look, Span, Styled, Text, Wrap};
use crate::render::layout::{TextMark, TextPlace, row_widths};
use crate::render::theme::{
    ABOVE_CONTROLS, MIN_WRAP, OUTLINE_RING, OUTLINE_RINGS, RULE_WIDTH, STRIKEOUT_HEIGHT,
    UNDERLINE_DEPTH,
};

/// How a span looks when its script doesn't say: as libass's own style.
const PLAIN: Look = Look {
    fill: 0xffff_ffff,
    secondary: 0x00ff_ffff,
    outline: 0x0000_00ff,
    shadow: 0x0000_007f,
    underline: false,
    strikeout: false,
    karaoke: None,
};

/// A line shaped and sized for painting, and where it goes.
struct Line<'a> {
    text: &'a Text,
    styled: &'a Styled,
    /// Its rows: in their fill colors, and in their outline and shadow
    /// colors if it has outlines and shadows drawn as text.
    fills: Vec<Rc<WrappedLine>>,
    outlines: Vec<Rc<WrappedLine>>,
    shadows: Vec<Rc<WrappedLine>>,
    /// Where in `text` each row starts, in bytes.
    starts: Vec<usize>,
    /// How many pixels a unit of the script is, across and down.
    scale: (f32, f32),
    font_size: f32,
    line_height: f32,
    wrap_width: f32,
    height: f32,
    /// How wide its outline is, and how far its shadow is, across and
    /// down, in pixels.
    outline: [f32; 2],
    shadow: [f32; 2],
    /// How far across its text goes from the left of where it wraps.
    extent: (f32, f32),
    /// The left of where it wraps, and its top.
    origin: (f32, f32),
    /// Where it was when last laid out, if it stays there.
    kept: Option<Area>,
    /// Where it shows, or (if inverse) doesn't.
    clip: Option<(Bounds<Pixels>, bool)>,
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
    lines.iter().flat_map(marks).collect()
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

/// The font `styled` names, if it's installed, else `family`.
fn family_of(styled: &Styled, family: &SharedString, window: &Window) -> SharedString {
    let named = SharedString::from(styled.font.to_string());
    let installed = !named.is_empty()
        && window
            .text_system()
            .font_id(&gpui::font(named.clone()))
            .is_ok();
    if installed { named } else { family.clone() }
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
    // A script's font size is the height of a line, ascent and descent.
    let font = gpui::font(family);
    let text_system = window.text_system();
    let font_id = text_system.resolve_font(&font);
    let cell = f32::from(text_system.ascent(font_id, px(1.)))
        + f32::from(text_system.descent(font_id, px(1.))).abs();
    // No taller than the picture, whatever the script says.
    let line_height = (styled.size * down * size).min(f32::from(place.visible.size.height));
    if line_height < 1.0 {
        return None;
    }
    let font_size = line_height / cell.max(0.5);
    let visible = f32::from(place.visible.size.width);
    let [left, right, _] = styled.margins;
    let wrap_width = match styled.position {
        Some(_) => (styled.canvas.0 - left - right) * across,
        None => visible - (left + right) * across,
    }
    .max(visible * MIN_WRAP);
    // Each part between line breaks, in a row of its own unless it's to
    // wrap, in which case each row is shaped on its own.
    let shape_range = |range: Range<usize>, color: fn(&Look) -> u32, window: &mut Window| {
        let runs = runs(text, range.clone(), &font, color);
        window
            .text_system()
            .shape_text(
                text.text[range].to_owned().into(),
                px(font_size),
                &runs,
                None,
                None,
            )
            .map(|lines| lines.into_iter().map(Rc::new).collect::<Vec<_>>())
            .unwrap_or_default()
    };
    let parts = shape_range(0..text.text.len(), |look| look.fill, window);
    let rows = rows_of(&text.text, &parts, wrap_width, styled.wrap);
    let wrapped = rows.len() > parts.len();
    let shaped = |color: fn(&Look) -> u32, window: &mut Window| {
        if wrapped {
            rows.iter()
                .flat_map(|row| shape_range(row.clone(), color, window))
                .collect()
        } else {
            shape_range(0..text.text.len(), color, window)
        }
    };
    let (x, y) = border_scale(styled, place);
    let outline = [styled.outline[0] * x, styled.outline[1] * y];
    let shadow = [styled.shadow[0] * x, styled.shadow[1] * y];
    let fills = if wrapped {
        shaped(|look| look.fill, window)
    } else {
        parts
    };
    let outlines = if outline.iter().any(|&width| width > 0.0) && !styled.boxed {
        shaped(|look| look.outline, window)
    } else {
        Vec::new()
    };
    let shadows = if shadow != [0.0; 2] && !styled.boxed {
        shaped(|look| look.shadow, window)
    } else {
        Vec::new()
    };
    let starts = rows.iter().map(|row| row.start).collect();
    let extent = extent(&fills, wrap_width, align(styled.alignment));
    let height = fills
        .iter()
        .map(|line| f32::from(line.size(px(line_height)).height))
        .sum();
    let clip = styled.clip.map(|clip| {
        let [left, top, right, bottom] = clip.rect;
        let (x1, y1) = on_picture(styled, place, (left, top));
        let (x2, y2) = on_picture(styled, place, (right, bottom));
        let bounds = Bounds::from_corners(
            point(px(x1.min(x2)), px(y1.min(y2))),
            point(px(x1.max(x2)), px(y1.max(y2))),
        );
        (bounds, clip.inverse)
    });
    Some(Line {
        text,
        styled,
        fills,
        outlines,
        shadows,
        starts,
        scale,
        font_size,
        line_height,
        wrap_width,
        height,
        outline,
        shadow,
        extent,
        origin: (0.0, 0.0),
        kept: None,
        clip,
    })
}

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

/// A run for each span of `text` within `range`, in `font` and the color
/// of its look `color` picks.
fn runs(text: &Text, range: Range<usize>, font: &Font, color: fn(&Look) -> u32) -> Vec<TextRun> {
    let mut end = 0;
    text.spans
        .iter()
        .filter_map(|span| {
            let start = end;
            end += span.len;
            let len = end.min(range.end).saturating_sub(start.max(range.start));
            (len > 0).then_some((span, len))
        })
        .map(|(span, len)| TextRun {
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
                ..font.clone()
            },
            color: rgba(color(&span.look.unwrap_or(PLAIN))).into(),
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
/// were the only one: the left of where it wraps, and its top.
fn alone(line: &Line, place: &TextPlace) -> (f32, f32) {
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

/// What a line draws, back to front: its shadow, its outline or box, its
/// text, and its underlines and strikethroughs; clipped, if it is.
fn marks(line: &Line) -> Vec<TextMark> {
    let align = align(line.styled.alignment);
    let line_height = px(line.line_height);
    let (x, mut y) = line.origin;
    // Each part's top, and its rows.
    let parts: Vec<(f32, Vec<(f32, f32)>)> = line
        .fills
        .iter()
        .map(|fill| {
            let top = y;
            y += f32::from(fill.size(line_height).height);
            (top, rows(fill, x, line.wrap_width, align))
        })
        .collect();
    let text = |wrapped: &Rc<WrappedLine>, top: f32, (dx, dy): (f32, f32)| {
        let tall = wrapped.size(line_height).height;
        TextMark::Line {
            line: wrapped.clone(),
            area: Bounds {
                origin: point(px(x + dx), px(top + dy)),
                size: size(px(line.wrap_width), tall),
            },
            line_height,
            align,
        }
    };
    let mut marks = Vec::new();
    let first = line
        .text
        .spans
        .first()
        .and_then(|span| span.look)
        .unwrap_or(PLAIN);
    let shadowed = (line.shadow[0], line.shadow[1]);
    if line.styled.boxed {
        let boxes = boxes(line, &parts);
        if line.shadow != [0.0; 2] {
            marks.extend(boxes.iter().map(|&bounds| TextMark::Background {
                bounds: bounds + point(px(shadowed.0), px(shadowed.1)),
                radius: px(0.),
                color: rgba(first.shadow).into(),
            }));
        }
        marks.extend(boxes.into_iter().map(|bounds| TextMark::Background {
            bounds,
            radius: px(0.),
            color: rgba(first.outline).into(),
        }));
    } else {
        // Translucent shadows are drawn once, so they don't darken where
        // copies would overlap.
        let opaque = line
            .text
            .spans
            .iter()
            .all(|span| span.look.unwrap_or(PLAIN).shadow & 0xff == 0xff);
        let mut around = vec![(0.0, 0.0)];
        if opaque {
            around.extend(ring(line.outline));
        }
        for (shadow, &(top, _)) in line.shadows.iter().zip(&parts) {
            for &(dx, dy) in &around {
                marks.push(text(shadow, top, (dx + shadowed.0, dy + shadowed.1)));
            }
        }
        let ring = ring(line.outline);
        for (outline, &(top, _)) in line.outlines.iter().zip(&parts) {
            marks.extend(ring.iter().map(|&offset| text(outline, top, offset)));
        }
    }
    for ((fill, (top, rows)), start) in line.fills.iter().zip(&parts).zip(&line.starts) {
        marks.push(text(fill, *top, (0.0, 0.0)));
        let spans = (&line.text.spans[..], *start);
        marks.extend(rules(fill, spans, rows, *top, line.line_height));
    }
    match line.clip {
        Some((bounds, inverse)) => vec![TextMark::Clipped {
            bounds,
            inverse,
            marks,
        }],
        None => marks,
    }
}

/// A box behind each row of `line`'s `parts` but empty ones, as far out as
/// its outline is wide across and down; only the first and last reach out
/// above and below.
fn boxes(line: &Line, parts: &[(f32, Vec<(f32, f32)>)]) -> Vec<Bounds<Pixels>> {
    let [beside, pad] = line.outline;
    let rows: Vec<(f32, f32, f32)> = parts
        .iter()
        .flat_map(|(top, rows)| {
            rows.iter()
                .enumerate()
                .map(move |(at, &(left, width))| (left, top + at as f32 * line.line_height, width))
        })
        .filter(|&(_, _, width)| width > 0.0)
        .collect();
    let last = rows.len().saturating_sub(1);
    rows.iter()
        .enumerate()
        .map(|(at, &(left, top, width))| {
            let above = if at == 0 { pad } else { 0.0 };
            let below = if at == last { pad } else { 0.0 };
            Bounds {
                origin: point(px(left - beside), px(top - above)),
                size: size(
                    px(width + 2.0 * beside),
                    px(line.line_height + above + below),
                ),
            }
        })
        .collect()
}

/// The underlines and strikethroughs of a part of a line: of its glyphs
/// in spans that have them, in their fill color, across its `rows` from
/// `top`. `spans` are the line's, and where in it the part starts.
fn rules(
    part: &WrappedLine,
    (spans, start): (&[Span], usize),
    rows: &[(f32, f32)],
    top: f32,
    line_height: f32,
) -> Vec<TextMark> {
    let layout = &part.unwrapped_layout;
    let (ascent, descent) = (f32::from(layout.ascent), f32::from(layout.descent));
    let baseline = (line_height - ascent - descent) / 2.0 + ascent;
    let thickness = (f32::from(layout.font_size) * RULE_WIDTH).max(1.0);
    // Each glyph's row, where it starts in it, and how its span looks.
    let mut glyphs: Vec<(usize, f32, Look)> = Vec::new();
    let mut boundaries = part.wrap_boundaries().iter().peekable();
    let (mut row, mut row_start) = (0, 0.0);
    let mut spans = spans.iter().scan(0, |end, span| {
        *end += span.len;
        Some((*end, span.look.unwrap_or(PLAIN)))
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
            while span.is_some_and(|(end, _)| end <= start + glyph.index) {
                span = spans.next();
            }
            let look = span.map_or(PLAIN, |(_, look)| look);
            glyphs.push((row, f32::from(glyph.position.x) - row_start, look));
        }
    }
    // Runs of glyphs in a row that look the same: their row, look, and
    // where they start and end in it.
    let mut runs: Vec<(usize, Look, f32, f32)> = Vec::new();
    for (at, &(row, x, look)) in glyphs.iter().enumerate() {
        let end = match glyphs.get(at + 1) {
            Some(&(next, x, _)) if next == row => x,
            _ => rows.get(row).map_or(x, |&(_, width)| width),
        };
        match runs.last_mut() {
            Some(run) if (run.0, run.1) == (row, look) => run.3 = end,
            _ => runs.push((row, look, x, end)),
        }
    }
    let mut marks = Vec::new();
    for (row, look, start, end) in runs {
        let Some(&(left, _)) = rows.get(row) else {
            continue;
        };
        let row_top = top + row as f32 * line_height;
        let lines = [
            (look.underline, baseline + descent * UNDERLINE_DEPTH),
            (look.strikeout, baseline - ascent * STRIKEOUT_HEIGHT),
        ];
        for (_, depth) in lines.into_iter().filter(|(on, _)| *on) {
            marks.push(TextMark::Background {
                bounds: Bounds {
                    origin: point(px(left + start), px(row_top + depth - thickness / 2.0)),
                    size: size(px((end - start).max(0.0)), px(thickness)),
                },
                radius: px(0.),
                color: Hsla::from(rgba(look.fill)),
            });
        }
    }
    marks
}

#[cfg(test)]
#[path = "tests/styled.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/styled_properties.rs"]
mod properties;
