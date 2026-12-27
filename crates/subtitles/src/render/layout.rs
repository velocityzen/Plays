//! Lays out text subtitles as a list of marks to paint.
//!
//! Text goes near the bottom of the picture, or where its cue places it, and
//! stays above the player controls. The text of ASS and SSA scripts is laid
//! out by the `styled` module.

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    Blur, Bounds, ContentTransform, Font, FontStyle, FontWeight, Hsla, Pixels, Projection,
    SharedString, TextAlign, TextRun, WindowTextSystem, WrappedLine, point, px, rgb, rgba, size,
};

use crate::ass::Edge;
use crate::cue::{Align, CueContent, Marquee, Placement, ScrollDirection, Span, Text, TextBox};
use crate::placing::{above_bottom, lift};
use crate::render::styled::{self, Places, Rules};
use crate::render::theme::{
    ABOVE_CONTROLS, BACKGROUND_PADDING, BACKGROUND_RADIUS, EDGE_OPACITY, EDGE_WIDTH, FONT_SIZE,
    LINE_HEIGHT, MAX_FONT_SIZE, MIN_FONT_SIZE, SHADOW_OFFSET, WRAP_WIDTH,
};
use crate::style::{SubtitleEdge, SubtitleStyle};
use crate::webvtt::{CueBox, Line, Region};
use crate::ycbcr::YCbCr;

/// How the picture is placed, rotated and cropped.
///
/// Implement it for the picture of your player, so that the subtitles follow
/// the picture.
pub trait Framing {
    /// Returns the position of the whole picture in `bounds`.
    ///
    /// If `cover` is `true`, the picture fills `bounds` and its edges can be
    /// outside. Otherwise, the whole picture is inside `bounds`.
    fn fit(&self, bounds: Bounds<Pixels>, cover: bool) -> Bounds<Pixels>;

    /// Returns the width and height of the decoded picture, at the scale at
    /// which it shows.
    ///
    /// `shown` is the area of the picture on the screen. The result is the
    /// size before the rotation, and it includes the parts that are cropped.
    fn decoded(&self, shown: Bounds<Pixels>) -> (f32, f32);

    /// Returns where a part of the decoded picture shows.
    ///
    /// `rect` is the left, top, width and height of the part, as fractions of
    /// the decoded picture. The result has the same four values as fractions
    /// of the picture on the screen. They are outside the range 0 to 1 if the
    /// part is cropped. The result also has the transformation to draw an
    /// image in this part.
    ///
    /// The mapping must be affine, which means that it only moves, scales,
    /// rotates, mirrors or crops the picture.
    fn place(&self, rect: [f32; 4]) -> ([f32; 4], ContentTransform);

    /// Returns the width and height of the decoded picture in pixels, if they
    /// are known.
    ///
    /// They are the units of ASS outlines and shadows if the script does not
    /// give others. The default implementation returns `None`.
    fn pixels(&self) -> Option<(f32, f32)> {
        None
    }

    /// Returns the color encoding of the picture, if it is known.
    ///
    /// The colors of an ASS script are converted from its own encoding to this
    /// one. The default implementation returns `None`, which leaves the colors
    /// as written.
    fn ycbcr(&self) -> Option<YCbCr> {
        None
    }
}

/// An outline is the text drawn in the edge color all around itself first.
const OUTLINE: [(f32, f32); 8] = [
    (-1.0, 0.0),
    (1.0, 0.0),
    (0.0, -1.0),
    (0.0, 1.0),
    (-0.7, -0.7),
    (0.7, -0.7),
    (-0.7, 0.7),
    (0.7, 0.7),
];

/// A shadow is the text drawn in the edge color below and to the right.
const SHADOW: [(f32, f32); 1] = [(SHADOW_OFFSET, SHADOW_OFFSET)];

/// A cue's text, shaped for painting.
struct Block {
    placement: Placement,
    /// Where a WebVTT cue's settings put it, over `placement`.
    line: Option<Line>,
    /// The region a WebVTT cue's settings put it in, over both.
    region: Option<Region>,
    /// MP4 timed text's box, which it's clipped to and scrolls in.
    text_box: Option<TextBox>,
    lines: Vec<Rc<WrappedLine>>,
    /// The same lines in the edge color, if there is an edge.
    edges: Vec<Rc<WrappedLine>>,
    height: f32,
    /// The left of the box its rows wrap in, and its width.
    x: f32,
    wrap_width: f32,
    /// How its rows line up in it.
    align: TextAlign,
    /// Its underlines and strikethroughs.
    rules: Vec<Mark>,
    /// What's behind its spans that have a background, under file styles.
    highlights: Vec<Mark>,
    /// The sizes it's drawn at: under file styles, as its text's size says.
    metrics: Metrics,
}

impl Block {
    /// Its left, top, right and bottom with its top at `y`: as wide as
    /// its widest line, lined up in its box.
    fn extent(&self, y: f32) -> [f32; 4] {
        let widest = self
            .lines
            .iter()
            .map(|line| f32::from(line.width()))
            .fold(0.0, f32::max);
        let left = self.x + lined_up(self.align, self.wrap_width, widest);
        [left, y, left + widest, y + self.height]
    }
}

/// How near boxes may come, in pixels, and still be clear of each other.
const NEAR: f32 = 0.5;

/// The sizes text is drawn at.
#[derive(Clone, Copy)]
struct Metrics {
    font_size: f32,
    line_height: f32,
    wrap_width: f32,
    /// The tallest a line is: the picture's height.
    tallest: f32,
}

/// The font family `style` names, or `default` if it names none.
pub(crate) fn family(style: &SubtitleStyle, default: &SharedString) -> SharedString {
    if style.font.is_empty() {
        default.clone()
    } else {
        SharedString::from(style.font.clone())
    }
}

/// Where text subtitles go.
pub(crate) struct TextPlace<'a> {
    /// Where the whole picture shows, some of it outside the block if it
    /// covers it.
    pub picture: Bounds<Pixels>,
    /// How it shows.
    pub framing: Option<&'a dyn Framing>,
    /// The part of the picture that shows, which the text is sized by.
    pub visible: Bounds<Pixels>,
    /// Where the text goes.
    pub area: Bounds<Pixels>,
    /// The top of the controls, while they show; text at the bottom goes
    /// above them.
    pub controls_top: Option<Pixels>,
    /// Whether an ASS line's outline and shadow are each drawn as one
    /// shape: into pixels Plays draws itself (`raster`), and on screen
    /// where gpui draws them (`Window::draws_shapes`), else as copies of
    /// its text.
    pub as_shapes: bool,
}

/// What text subtitles draw, in order.
pub(crate) enum TextMark {
    /// A box behind a row of text.
    Background {
        bounds: Bounds<Pixels>,
        radius: Pixels,
        color: Hsla,
    },
    /// A line of text, wrapped into rows, each lined up across `area` as
    /// `align` says, its baseline `lowered` below where gpui puts it.
    Line {
        line: Rc<WrappedLine>,
        area: Bounds<Pixels>,
        line_height: Pixels,
        align: TextAlign,
        lowered: Pixels,
    },
    /// Marks that show only within `bounds`, or (`inverse`) only outside
    /// them.
    Clipped {
        bounds: Bounds<Pixels>,
        inverse: bool,
        marks: Vec<TextMark>,
    },
    /// Marks that show only within the shape `edges` outline, or
    /// (`inverse`) only outside it, as much as it covers each pixel: an ASS
    /// line's vector clip.
    Shaped {
        edges: Arc<[Edge]>,
        inverse: bool,
        marks: Vec<TextMark>,
    },
    /// Marks that make one shape, `grown` by an ellipse as wide across and
    /// down: an ASS line's outline or shadow, or the settings' outline,
    /// drawn as one, each pixel in the color of the mark that covers it
    /// most, cut out where `cut` covers it in a color that isn't clear.
    /// Made `as_shapes` alone.
    Shape {
        marks: Vec<TextMark>,
        grown: [f32; 2],
        cut: Vec<TextMark>,
    },
    /// Marks drawn through `projection`: an ASS line's run of glyphs
    /// turned, slanted or stretched, and what's drawn with it.
    Transformed {
        projection: Projection,
        marks: Vec<TextMark>,
    },
    /// Marks drawn apart, then blurred as `blur` says and laid over what's
    /// under them once: an ASS line's run's outline, shadow or fill, as
    /// libass blurs them.
    Blurred { blur: Blur, marks: Vec<TextMark> },
}

/// Lay out the text of `cues` in `place`, in `style` (clamped) and the
/// font `family`; an ASS or SSA track's as its script says, unless the
/// style says not to, those of its lines that collide where `places` had
/// them if they still can be.
pub(crate) fn text_marks(
    cues: &[Arc<CueContent>],
    style: &SubtitleStyle,
    family: &SharedString,
    place: &TextPlace,
    places: &mut Places,
    text_system: &WindowTextSystem,
) -> Vec<TextMark> {
    let (styled, plain): (Vec<&Text>, Vec<&Text>) = cues
        .iter()
        .flat_map(|cue| &cue.texts)
        .partition(|text| style.file_styles && text.styled.is_some());
    let mut marks = plain_marks(&plain, style, family, place, text_system);
    marks.extend(styled::styled_marks(
        &styled,
        style.size,
        family,
        place,
        places,
        text_system,
    ));
    marks
}

/// Lay out `texts` in `place` as `style` says: those a WebVTT cue's
/// settings put in a region stacked up in it, those they give a line on
/// it clear of the rest; the rest stacked down from the top or middle,
/// the first highest, or up from the bottom, the first lowest.
fn plain_marks(
    texts: &[&Text],
    style: &SubtitleStyle,
    family: &SharedString,
    place: &TextPlace,
    text_system: &WindowTextSystem,
) -> Vec<TextMark> {
    let area = place.area;
    let (left, top) = (f32::from(area.left()), f32::from(area.top()));
    let (width, height) = (f32::from(area.size.width), f32::from(area.size.height));
    let font_size = font_size(place, style);
    let metrics = Metrics {
        font_size,
        line_height: font_size * LINE_HEIGHT,
        wrap_width: width * WRAP_WIDTH,
        tallest: f32::from(place.visible.size.height),
    };
    let blocks: Vec<Block> = texts
        .iter()
        .map(|text| block(text, &metrics, (left, width), family, style, text_system))
        .collect();
    let mut marks = Vec::new();
    if blocks.is_empty() {
        return marks;
    }
    let drawn = (style, place.as_shapes);

    let offset = above_bottom(height, style);
    let bottom = lowest(place, style, font_size);

    let mut taken = stack(&blocks, (top, height), (offset, bottom), drawn, &mut marks);
    let area = [left, top, width, height];
    let rows = (metrics.line_height, bottom);
    stack_regions(&blocks, rows, area, drawn, &mut marks);
    let between = (top + offset, bottom);
    for block in &blocks {
        let (Some(line), None) = (block.line, block.text_box) else {
            continue;
        };
        let (wanted, step) = wanted(line, block, metrics.line_height, (top, height), between);
        let y = settle(block, wanted, step, between, &taken);
        taken.push(block.extent(y));
        draw(block, (0.0, y), drawn, &mut marks);
    }
    for block in &blocks {
        in_text_box(
            block,
            (metrics.line_height, between),
            area,
            drawn,
            &mut marks,
        );
    }
    marks
}

/// The size of text in `place`, as `style` has it: a share of the height
/// of the picture that shows, within bounds, times the style's size.
pub(crate) fn font_size(place: &TextPlace, style: &SubtitleStyle) -> f32 {
    (f32::from(place.visible.size.height) * FONT_SIZE).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
        * style.size
}

/// The lowest subtitles at the bottom go in `place`, as `style` has it,
/// for text `font_size` big: the style's height above the bottom of the
/// area, as much of the area's height, `MIN_BOTTOM` at the least; and
/// above the controls while they show, by a quarter of the text's size,
/// where that's higher. Every kind comes down no lower: text stacked
/// there; and text in a box, a region's, and bitmaps, wherever their
/// files put them, rising to it (`lift`).
pub(crate) fn lowest(place: &TextPlace, style: &SubtitleStyle, font_size: f32) -> f32 {
    let area = place.area;
    let above = f32::from(area.bottom()) - above_bottom(f32::from(area.size.height), style);
    place.controls_top.map_or(above, |controls| {
        above.min(f32::from(controls) - font_size * ABOVE_CONTROLS)
    })
}

/// `blocks` placed at the top, middle or bottom of the area from `top`,
/// `height` tall, but those a WebVTT cue's settings give a line or a
/// region: stacked down from `offset` below its top or from its middle,
/// the first highest, or up from `bottom`, the first lowest, their marks
/// drawn into `marks` as `drawn` says; and where each went, if any block
/// has a line.
fn stack(
    blocks: &[Block],
    (top, height): (f32, f32),
    (offset, bottom): (f32, f32),
    drawn: (&SubtitleStyle, bool),
    marks: &mut Vec<TextMark>,
) -> Vec<[f32; 4]> {
    // Where blocks went, which those on a line of their own go clear of.
    let lined = blocks.iter().any(|block| block.line.is_some());
    let mut taken = Vec::new();
    for placement in [Placement::Top, Placement::Middle, Placement::Bottom] {
        let stacked = || {
            blocks.iter().filter(move |block| {
                block.line.is_none() && block.region.is_none() && block.placement == placement
            })
        };
        // Up from the bottom, the first lowest, as the WebVTT spec and
        // libass stack them; down from the top and middle.
        let up = placement == Placement::Bottom;
        let mut y = match placement {
            Placement::Top => top + offset,
            Placement::Middle => {
                top + (height - stacked().map(|block| block.height).sum::<f32>()) / 2.0
            }
            Placement::Bottom => bottom,
        };
        for block in stacked() {
            let at = if up { y - block.height } else { y };
            if lined {
                taken.push(block.extent(at));
            }
            draw(block, (0.0, at), drawn, marks);
            y = if up { at } else { at + block.height };
        }
    }
    taken
}

/// Each region's blocks of `blocks`, the first of it found, on `area`
/// (its left, top, width and height), in rows `line_height` tall: stacked
/// up from its bottom, those past its top cut off, their marks drawn into
/// `marks` as `drawn` says; the region risen as far as it must to come
/// down no lower than `lowest`.
fn stack_regions(
    blocks: &[Block],
    (line_height, lowest): (f32, f32),
    [left, top, width, height]: [f32; 4],
    drawn: (&SubtitleStyle, bool),
    marks: &mut Vec<TextMark>,
) {
    for (at, region) in blocks
        .iter()
        .enumerate()
        .filter_map(|(at, block)| Some((at, block.region?)))
    {
        if blocks[..at]
            .iter()
            .any(|block| block.region == Some(region))
        {
            continue;
        }
        let (across, wide) = region.across();
        let (down, high) = region.down(line_height / height);
        let rise = lift(top + (down + high) * height, lowest);
        let bounds = Bounds {
            origin: point(px(left + across * width), px(top + down * height - rise)),
            size: size(px(wide * width), px(high * height)),
        };
        let inside = || blocks.iter().filter(|block| block.region == Some(region));
        let mut y = f32::from(bounds.bottom()) - inside().map(|block| block.height).sum::<f32>();
        let mut clipped = Vec::new();
        for block in inside() {
            draw(block, (0.0, y), drawn, &mut clipped);
            y += block.height;
        }
        marks.push(TextMark::Clipped {
            bounds,
            inverse: false,
            marks: clipped,
        });
    }
}

/// `block` in its text box on `area` (its left, top, width and height),
/// if it has one, into `marks`: still, where the box puts it, its rows
/// past the box shown too; scrolling, as far as it's scrolled through the
/// box, clipped to it. Either rises as far as it must to come down no
/// lower than where text stacks to (`lowest`), as `lines` has it with the
/// rows' height and where they go between.
fn in_text_box(
    block: &Block,
    (line_height, between): (f32, (f32, f32)),
    [left, top, width, height]: [f32; 4],
    drawn: (&SubtitleStyle, bool),
    marks: &mut Vec<TextMark>,
) {
    let (Some(line), Some(text_box)) = (block.line, block.text_box) else {
        return;
    };
    let (y, _) = wanted(line, block, line_height, (top, height), between);
    let lifted = |bottom: f32| lift(bottom, between.1);
    let Some(marquee) = text_box.marquee else {
        let lift = lifted(y + block.height);
        draw(block, (0.0, y - lift), drawn, marks);
        return;
    };
    let [l, t, r, b] = text_box.rect;
    let lift = lifted(top + b * height);
    let corners = [
        left + l * width,
        top + t * height - lift,
        left + r * width,
        top + b * height - lift,
    ];
    let (dx, dy) = scrolled(block, marquee, y - lift, corners);
    let mut clipped = Vec::new();
    draw(block, (dx, y - lift + dy), drawn, &mut clipped);
    let [l, t, r, b] = corners;
    marks.push(TextMark::Clipped {
        bounds: Bounds {
            origin: point(px(l), px(t)),
            size: size(px(r - l), px(b - t)),
        },
        inverse: false,
        marks: clipped,
    });
}

/// Where a ticker's rows, `lines`, start, lined up in its box (from `x`,
/// `room` wide) as its widest is, and how wide that is.
fn in_a_row(lines: &[Rc<WrappedLine>], align: TextAlign, (x, room): (f32, f32)) -> (f32, f32) {
    let widest = lines
        .iter()
        .map(|line| f32::from(line.width()))
        .fold(0.0, f32::max);
    (x + lined_up(align, room, widest), widest)
}

/// How far `marquee` has moved `block`, its top at `y` where it would be
/// still, through its box (its left, top, right and bottom): across, and
/// down.
fn scrolled(
    block: &Block,
    marquee: Marquee,
    y: f32,
    [left, top, right, bottom]: [f32; 4],
) -> (f32, f32) {
    let [first, _, last, _] = block.extent(y);
    // From just outside its box, and till it's just outside it.
    let way = match marquee.direction {
        ScrollDirection::Up => (bottom - y, y + block.height - top),
        ScrollDirection::Down => (y + block.height - top, bottom - y),
        ScrollDirection::Left => (right - first, last - left),
        ScrollDirection::Right => (last - left, right - first),
    };
    let moved = marquee.offset(way);
    match marquee.direction {
        ScrollDirection::Up => (0.0, -moved),
        ScrollDirection::Down => (0.0, moved),
        ScrollDirection::Left => (-moved, 0.0),
        ScrollDirection::Right => (moved, 0.0),
    }
}

/// `block`'s marks with its top at `y`, moved `dx` across, as `style`
/// draws text in rows as its metrics say: each row's background, edges
/// and rules under its text. `as_shapes`, its outline is one shape of its
/// rows and rules grown as wide as it is, over all their backgrounds.
fn draw(
    block: &Block,
    (dx, y): (f32, f32),
    (style, as_shapes): (&SubtitleStyle, bool),
    marks: &mut Vec<TextMark>,
) {
    let metrics = &block.metrics;
    let edge_offsets: &[(f32, f32)] = match style.edge {
        SubtitleEdge::None => &[],
        SubtitleEdge::Outline => &OUTLINE,
        SubtitleEdge::Shadow => &SHADOW,
    };
    let edge_width = (metrics.font_size * EDGE_WIDTH).max(1.0);
    let edge_color = Hsla::from(rgb(style.edge_color.0)).opacity(EDGE_OPACITY);
    let background = Hsla::from(rgb(style.background.0)).opacity(style.background_opacity);
    let line_height = px(metrics.line_height);
    let x = block.x + dx;
    let line_mark = |line: &Rc<WrappedLine>, (x, y): (f32, f32)| TextMark::Line {
        line: line.clone(),
        area: Bounds {
            origin: point(px(x), px(y)),
            size: size(px(block.wrap_width), line.size(line_height).height),
        },
        line_height,
        align: block.align,
        lowered: px(0.),
    };
    let rule =
        |[left, top, width, height]: [f32; 4], (x, y): (f32, f32), color| TextMark::Background {
            bounds: Bounds {
                origin: point(px(x + left), px(y + top)),
                size: size(px(width), px(height)),
            },
            radius: px(0.),
            color,
        };
    let rules = |i: usize| block.rules.iter().filter(move |(of, ..)| *of == i);
    // Under row `i` at `y`: its background and highlights.
    let under = |i: usize, line: &Rc<WrappedLine>, y: f32, marks: &mut Vec<TextMark>| {
        if style.background_opacity > 0.0 {
            marks.extend(backgrounds(line, (x, y), block, metrics, background));
        }
        marks.extend(
            block
                .highlights
                .iter()
                .filter(|(of, ..)| *of == i)
                .map(|(_, bounds, color)| rule(*bounds, (x, y), *color)),
        );
    };
    // Its edge and rules, off it by each of `offsets`.
    let edge = |i: usize, y: f32, offsets: &[(f32, f32)], marks: &mut Vec<TextMark>| {
        let Some(edge) = block.edges.get(i) else {
            return;
        };
        for (dx, dy) in offsets {
            let at = (x + dx * edge_width, y + dy * edge_width);
            marks.push(line_mark(edge, at));
            marks.extend(rules(i).map(|(_, bounds, _)| rule(*bounds, at, edge_color)));
        }
    };
    // Its text and rules.
    let over = |i: usize, line: &Rc<WrappedLine>, y: f32, marks: &mut Vec<TextMark>| {
        marks.push(line_mark(line, (x, y)));
        marks.extend(rules(i).map(|(_, bounds, color)| rule(*bounds, (x, y), *color)));
    };
    let rows = block.lines.iter().enumerate().scan(y, |y, (i, line)| {
        let top = *y;
        *y += f32::from(line.size(line_height).height);
        Some((i, line, top))
    });
    if as_shapes && style.edge == SubtitleEdge::Outline {
        let mut shape = Vec::new();
        for (i, line, y) in rows.clone() {
            under(i, line, y, marks);
            edge(i, y, &[(0.0, 0.0)], &mut shape);
        }
        marks.push(TextMark::Shape {
            marks: shape,
            grown: [edge_width; 2],
            cut: Vec::new(),
        });
        for (i, line, y) in rows {
            over(i, line, y, marks);
        }
    } else {
        for (i, line, y) in rows {
            under(i, line, y, marks);
            edge(i, y, edge_offsets, marks);
            over(i, line, y, marks);
        }
    }
}

/// A cue's text shaped as `metrics` say, under file styles at its own
/// size and in its spans' fonts, in the box its WebVTT settings (or its
/// region) give it across the area from `left`, `width` wide, or in the
/// middle.
fn block(
    text: &Text,
    metrics: &Metrics,
    (left, width): (f32, f32),
    family: &SharedString,
    style: &SubtitleStyle,
    text_system: &WindowTextSystem,
) -> Block {
    // No taller than the picture, whatever the file says, as a script's
    // lines aren't.
    let size = if style.file_styles { text.size } else { 1.0 };
    let size = size.min(metrics.tallest / metrics.line_height);
    let metrics = &Metrics {
        font_size: metrics.font_size * size,
        line_height: metrics.line_height * size,
        ..*metrics
    };
    let cue_box = text.cue_box;
    let align = match cue_box.map_or(text.align, |cue_box| cue_box.align) {
        Align::Left => TextAlign::Left,
        Align::Center => TextAlign::Center,
        Align::Right => TextAlign::Right,
    };
    let (x, wrap_width) = box_across(cue_box, metrics, (left, width));
    let text_box = text.text_box.as_deref().copied();
    // Scrolled across, its rows run on past its box, as a ticker's.
    let ticker = text_box
        .and_then(|text_box| text_box.marquee)
        .is_some_and(|marquee| marquee.direction.is_across());
    let metrics = Metrics {
        wrap_width: if ticker { f32::MAX } else { wrap_width },
        ..*metrics
    };
    let settings_color: Hsla = rgb(style.color.0).into();
    // Under file styles, as its tags color it.
    let color = |span: &Span| match span.color {
        Some(color) if style.file_styles => rgb(color).into(),
        _ => settings_color,
    };
    let families = families(text, family, style, text_system);
    let lines = shape(text, &color, &metrics, &families, style, text_system);
    let edges = edges(text, &metrics, &families, style, text_system);
    let height = lines
        .iter()
        .map(|line| f32::from(line.size(px(metrics.line_height)).height))
        .sum();
    let (x, wrap_width) = if ticker {
        in_a_row(&lines, align, (x, wrap_width))
    } else {
        (x, wrap_width)
    };
    let rules = rules_in(
        text,
        &lines,
        (wrap_width, align),
        (&metrics, family),
        &color,
        text_system,
    );
    let highlighted = style.file_styles && text.spans.iter().any(|span| span.background.is_some());
    let highlights = if highlighted {
        highlights(text, &lines, (wrap_width, align), metrics.line_height)
    } else {
        Vec::new()
    };
    Block {
        placement: text.placement,
        line: cue_box.and_then(|cue_box| cue_box.line),
        region: cue_box.and_then(|cue_box| cue_box.region),
        text_box,
        lines,
        edges,
        height,
        x,
        wrap_width,
        align,
        rules,
        highlights,
        metrics,
    }
}

/// Where a cue's rows wrap across the area from `left`, `width` wide: from
/// the left of the box its WebVTT settings (`cue_box`), or its region,
/// give it, as wide as it is; else in the middle, as wide as `metrics`
/// say.
fn box_across(cue_box: Option<CueBox>, metrics: &Metrics, (left, width): (f32, f32)) -> (f32, f32) {
    match cue_box.and_then(|cue_box| cue_box.across) {
        // Never narrower than a letter, nor past the right.
        Some((at, share)) => {
            let wrap_width = (share * width).max(metrics.font_size);
            (
                (left + at * width).min(left + width - wrap_width),
                wrap_width,
            )
        }
        None => (
            left + (width - metrics.wrap_width) / 2.0,
            metrics.wrap_width,
        ),
    }
}

/// `text` shaped in rows as `metrics` say, in its fonts of `families`,
/// all in the edge color, if `style` has an edge; none if not.
fn edges(
    text: &Text,
    metrics: &Metrics,
    families: &[SharedString],
    style: &SubtitleStyle,
    text_system: &WindowTextSystem,
) -> Vec<Rc<WrappedLine>> {
    match style.edge {
        SubtitleEdge::None => Vec::new(),
        SubtitleEdge::Outline | SubtitleEdge::Shadow => {
            let edge_color = Hsla::from(rgb(style.edge_color.0)).opacity(EDGE_OPACITY);
            let edged = |_: &Span| edge_color;
            shape(text, &edged, metrics, families, style, text_system)
        }
    }
}

/// The underlines and strikethroughs of `text`, shaped as `lines` in rows
/// lined up across `wrap_width` as `align` says, where the font `family`
/// has them at `metrics`' sizes, each in its span's `color`; none if it
/// has none.
fn rules_in(
    text: &Text,
    lines: &[Rc<WrappedLine>],
    (wrap_width, align): (f32, TextAlign),
    (metrics, family): (&Metrics, &SharedString),
    color: &dyn Fn(&Span) -> Hsla,
    text_system: &WindowTextSystem,
) -> Vec<Mark> {
    let ruled = text
        .spans
        .iter()
        .any(|span| span.underline || span.strikeout);
    if ruled {
        let font = gpui::font(family.clone());
        let font_id = text_system.resolve_font(&font);
        let ruled = Rules::of(text_system, font_id, px(metrics.font_size));
        rules(
            text,
            lines,
            (wrap_width, align),
            (ruled, metrics.line_height),
            color,
        )
    } else {
        Vec::new()
    }
}

/// The font `family` first, then those of `text`'s spans in turn
/// (`Span::font`): under file styles, each that's installed, else
/// `family`.
fn families(
    text: &Text,
    family: &SharedString,
    style: &SubtitleStyle,
    text_system: &WindowTextSystem,
) -> Vec<SharedString> {
    let mut families = Vec::with_capacity(text.fonts.len() + 1);
    families.push(family.clone());
    families.extend(text.fonts.iter().map(|font| {
        if !style.file_styles || font.is_empty() {
            return family.clone();
        }
        let named = SharedString::from(font.clone());
        let installed = text_system.font_id(&gpui::font(named.clone())).is_ok();
        if installed { named } else { family.clone() }
    }));
    families
}

/// Where the underlines and strikethroughs of `text`, shaped as `lines`,
/// go: across the glyphs of its spans that have them, row by row, each
/// row lined up across `wrap_width` as `align` says, as gpui lines them
/// up; centred on the font's underline and halfway up its x-height
/// (`ruled`), in rows `line_height` tall; each in its span's `color`.
fn rules(
    text: &Text,
    lines: &[Rc<WrappedLine>],
    (wrap_width, align): (f32, TextAlign),
    (ruled, line_height): (Rules, f32),
    color: &dyn Fn(&Span) -> Hsla,
) -> Vec<Mark> {
    let mut rules = Vec::new();
    let place = (wrap_width, align, line_height);
    glyphs(
        text,
        lines,
        place,
        |i, span, [left, top, width], baseline| {
            let top = top - ruled.thickness / 2.0;
            let marked = [
                (span.underline, baseline + ruled.underline),
                (span.strikeout, baseline - ruled.strikeout),
            ];
            for (_, middle) in marked.into_iter().filter(|(on, _)| *on) {
                let bounds = [left, top + middle, width, ruled.thickness];
                run_on(&mut rules, (i, bounds, color(span)));
            }
        },
    );
    rules
}

/// What's behind the glyphs of `text`'s spans that have a background,
/// shaped as `lines`: each row's height, lined up as `rules` are.
fn highlights(
    text: &Text,
    lines: &[Rc<WrappedLine>],
    (wrap_width, align): (f32, TextAlign),
    line_height: f32,
) -> Vec<Mark> {
    let mut highlights = Vec::new();
    let place = (wrap_width, align, line_height);
    glyphs(text, lines, place, |i, span, [left, top, width], _| {
        if let Some(background) = span.background {
            let bounds = [left, top, width, line_height];
            run_on(&mut highlights, (i, bounds, rgba(background).into()));
        }
    });
    highlights
}

/// What's drawn of a line of a block: the line it's of, where in it
/// (left, top, width and height from where it's drawn), and its color.
type Mark = (usize, [f32; 4], Hsla);

/// `mark` added to `marks`, run on from the last where it's the same
/// color, as high, on the same line, and goes on from it.
fn run_on(marks: &mut Vec<Mark>, (i, bounds, color): Mark) {
    match marks.last_mut() {
        Some((of, last, was))
            if *of == i
                && *was == color
                && last[1] == bounds[1]
                && (last[0] + last[2] - bounds[0]).abs() < NEAR =>
        {
            last[2] += bounds[2];
        }
        _ => marks.push((i, bounds, color)),
    }
}

/// Each glyph of `text`, shaped as `lines`, given with the line it's of,
/// its span, its left and its row's top (each row lined up across
/// `wrap_width` as `align` says, as gpui lines them up, in rows
/// `line_height` tall) and how far it reaches across; and its line's
/// baseline.
fn glyphs(
    text: &Text,
    lines: &[Rc<WrappedLine>],
    (wrap_width, align, line_height): (f32, TextAlign, f32),
    mut each: impl FnMut(usize, &Span, [f32; 3], f32),
) {
    // Where each span ends, as a glyph's is looked for among them.
    let mut end = 0;
    let ends: Vec<usize> = (text.spans.iter())
        .map(|span| {
            end += span.len;
            end
        })
        .collect();
    let mut start = 0;
    for ((i, line), part) in lines.iter().enumerate().zip(text.text.split('\n')) {
        let layout = &line.unwrapped_layout;
        let (ascent, descent) = (f32::from(layout.ascent), f32::from(layout.descent));
        let baseline = (line_height - ascent - descent) / 2.0 + ascent;
        let widths = row_widths(line);
        let boundaries = line.wrap_boundaries();
        let glyphs: Vec<(usize, usize, f32, usize)> = layout
            .runs
            .iter()
            .enumerate()
            .flat_map(|(run_ix, run)| {
                run.glyphs.iter().enumerate().map(move |(glyph_ix, glyph)| {
                    (run_ix, glyph_ix, f32::from(glyph.position.x), glyph.index)
                })
            })
            .collect();
        let (mut row, mut row_start) = (0, 0.0);
        for (at, &(run_ix, glyph_ix, x, index)) in glyphs.iter().enumerate() {
            if boundaries
                .get(row)
                .is_some_and(|boundary| (boundary.run_ix, boundary.glyph_ix) == (run_ix, glyph_ix))
            {
                row += 1;
                row_start = x;
            }
            let end = glyphs
                .get(at + 1)
                .map_or(f32::from(layout.width), |&(_, _, x, _)| x);
            let past = ends.partition_point(|&end| end <= start + index);
            let Some(span) = text.spans.get(past) else {
                continue;
            };
            let left = lined_up(align, wrap_width, widths.get(row).copied().unwrap_or(0.0)) + x
                - row_start;
            each(i, span, [left, row as f32 * line_height, end - x], baseline);
        }
        start += part.len() + 1;
    }
}

/// Where `block`'s top is wanted on its `line`, and the way it moves to
/// be clear: rows down from the top or up from the bottom of where text
/// stacks (`upper` to `lower`), a row (`step`) at a time on its way; a
/// share of the whole way down the area (`top`, `height` tall), to where
/// it's nearest.
fn wanted(
    line: Line,
    block: &Block,
    step: f32,
    (top, height): (f32, f32),
    (upper, lower): (f32, f32),
) -> (f32, Option<f32>) {
    match line {
        Line::Rows(rows) if rows >= 0 => (upper + rows as f32 * step, Some(step)),
        Line::Rows(rows) => (lower + (rows + 1) as f32 * step - block.height, Some(-step)),
        Line::Share { at, anchor } => (top + at * height - anchor.share() * block.height, None),
    }
}

/// The most boxes a cue on a line of its own is kept clear of: past them,
/// which only a hostile file shows at once, it goes where it's wanted, as
/// keeping each clear of all the rest takes as many steps as their cube.
const MAX_KEPT_CLEAR: usize = 64;

#[cfg(test)]
thread_local! {
    /// How many boxes taken cues on lines of their own have been checked
    /// against, kept clear of them.
    pub(crate) static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Where a block wanted with its top at `wanted` goes, between `upper` and
/// `lower`, clear of what's `taken`, as the WebVTT spec moves cue boxes:
/// moved a row (`step`) at a time its own way, then the other; or, without
/// a step, to the nearest place, just above or below what's in the way,
/// the higher of two as near. Where nowhere is clear, or more than
/// `MAX_KEPT_CLEAR` are taken, there.
fn settle(
    block: &Block,
    wanted: f32,
    step: Option<f32>,
    (upper, lower): (f32, f32),
    taken: &[[f32; 4]],
) -> f32 {
    let fitted = wanted.min(lower - block.height).max(upper);
    if taken.len() > MAX_KEPT_CLEAR {
        return fitted;
    }
    let fits = |y: f32| y >= upper - NEAR && y + block.height <= lower + NEAR;
    let clear = |y: f32| {
        let [left, top, right, bottom] = block.extent(y);
        taken.iter().all(|&[l, t, r, b]| {
            #[cfg(test)]
            LOOKED.with(|looked| looked.set(looked.get() + 1));
            r <= left + NEAR || l >= right - NEAR || b <= top + NEAR || t >= bottom - NEAR
        })
    };
    let Some(step) = step else {
        let beside = taken
            .iter()
            .flat_map(|&[_, top, _, bottom]| [bottom, top - block.height]);
        return std::iter::once(fitted)
            .chain(beside)
            .filter(|&y| fits(y) && clear(y))
            .min_by(|a, b| {
                (a - fitted)
                    .abs()
                    .total_cmp(&(b - fitted).abs())
                    .then(a.total_cmp(b))
            })
            .unwrap_or(fitted);
    };
    for step in [step, -step] {
        let mut y = fitted;
        while fits(y) {
            if clear(y) {
                return y;
            }
            y += step;
        }
    }
    fitted
}

/// A box behind each row a line of text wrapped into, but empty ones,
/// lined up as `block`'s rows are.
fn backgrounds(
    line: &WrappedLine,
    (x, y): (f32, f32),
    block: &Block,
    metrics: &Metrics,
    color: Hsla,
) -> impl Iterator<Item = TextMark> {
    let padding = metrics.font_size * BACKGROUND_PADDING;
    let line_height = metrics.line_height;
    let radius = px(metrics.font_size * BACKGROUND_RADIUS);
    let (wrap_width, align) = (block.wrap_width, block.align);
    row_widths(line)
        .into_iter()
        .enumerate()
        .filter(|(_, width)| *width > 0.0)
        .map(move |(row, width)| TextMark::Background {
            bounds: Bounds {
                origin: point(
                    px(x + lined_up(align, wrap_width, width) - padding),
                    px(y + row as f32 * line_height),
                ),
                size: size(px(width + 2.0 * padding), px(line_height)),
            },
            radius,
            color,
        })
}

/// How far into `room` a row `width` wide starts, lined up as `align`
/// says, as gpui lines rows up.
pub(crate) fn lined_up(align: TextAlign, room: f32, width: f32) -> f32 {
    match align {
        TextAlign::Left => 0.0,
        TextAlign::Center => (room - width) / 2.0,
        TextAlign::Right => room - width,
    }
}

/// How wide each row of a wrapped line is, measured as gpui centers them:
/// from the first glyph of a row to the first glyph of the next, which is
/// less than nothing where its letters are set back further than they're
/// wide.
pub(crate) fn row_widths(line: &WrappedLine) -> Vec<f32> {
    let layout = &line.unwrapped_layout;
    let mut edges = vec![0.0];
    for boundary in line.wrap_boundaries() {
        let glyph = layout
            .runs
            .get(boundary.run_ix)
            .and_then(|run| run.glyphs.get(boundary.glyph_ix));
        if let Some(glyph) = glyph {
            edges.push(f32::from(glyph.position.x));
        }
    }
    edges.push(f32::from(layout.width));
    edges.windows(2).map(|pair| pair[1] - pair[0]).collect()
}

/// `text` shaped in rows as `metrics` say, each span in its color and in
/// its font of `families` (`families`).
fn shape(
    text: &Text,
    color: &dyn Fn(&Span) -> Hsla,
    metrics: &Metrics,
    families: &[SharedString],
    style: &SubtitleStyle,
    text_system: &WindowTextSystem,
) -> Vec<Rc<WrappedLine>> {
    let weight = style.weight.value();
    let runs: Vec<TextRun> = text
        .spans
        .iter()
        .map(|span| TextRun {
            len: span.len,
            font: Font {
                family: families
                    .get(usize::from(span.font))
                    .unwrap_or(&families[0])
                    .clone(),
                weight: FontWeight(if span.bold {
                    (weight + 300.0).min(900.0)
                } else {
                    weight
                }),
                style: if span.italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                },
                ..gpui::font(families[0].clone())
            },
            color: color(span),
            background_color: None,
            underline: None,
            strikethrough: None,
        })
        .collect();
    text_system
        .shape_text(
            text.text.clone().into(),
            px(metrics.font_size),
            &runs,
            Some(px(metrics.wrap_width)),
            None,
        )
        .map(|lines| lines.into_iter().map(Rc::new).collect())
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "tests/layout.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/layout_properties.rs"]
mod properties;
