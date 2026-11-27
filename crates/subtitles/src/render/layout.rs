//! Text subtitles laid out as marks to paint: in the settings' style, near
//! the bottom of the picture (or top, or middle, if the cue says), sized
//! to it, and above the controls while they show; an ASS or SSA track's
//! as its script has them (see [`styled`](crate::render::styled)).

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    Bounds, ContentTransform, Font, FontStyle, FontWeight, Hsla, Pixels, SharedString, TextAlign,
    TextRun, Window, WrappedLine, point, px, rgb, size,
};

use crate::cue::{CueContent, Placement, Text};
use crate::render::styled::{self, Places};
use crate::render::theme::{
    ABOVE_CONTROLS, BACKGROUND_PADDING, BACKGROUND_RADIUS, EDGE_OPACITY, EDGE_WIDTH, FONT_SIZE,
    LINE_HEIGHT, MAX_FONT_SIZE, MIN_BOTTOM, MIN_FONT_SIZE, SHADOW_OFFSET, WRAP_WIDTH,
};
use crate::style::{SubtitleEdge, SubtitleStyle};
use crate::ycbcr::YCbCr;

/// How a picture shows: where it fits in a block, and how it's turned and
/// cropped, which subtitles placed on it follow.
pub trait Framing {
    /// Where the picture goes in `bounds`: fitted in them, or covering
    /// them.
    fn fit(&self, bounds: Bounds<Pixels>, cover: bool) -> Bounds<Pixels>;

    /// How wide and tall the decoded picture is when what's kept of it
    /// shows at `shown`: before it's turned, and with what's cropped away.
    fn decoded(&self, shown: Bounds<Pixels>) -> (f32, f32);

    /// Where a part of the decoded picture (`[x, y, width, height]`, in
    /// fractions of it) shows, in fractions of the shown picture (past 0
    /// to 1 where cropped away), and how to sample a picture of just that
    /// part to draw it there. Points go where an affine map takes them
    /// (turns, mirrors, crops): text laid out is kept while three corners
    /// go where they went.
    fn place(&self, rect: [f32; 4]) -> ([f32; 4], ContentTransform);

    /// How many pixels across and down the decoded picture has, if it's
    /// known: the size ASS outlines and shadows are in unless their script
    /// says otherwise.
    fn pixels(&self) -> Option<(f32, f32)> {
        None
    }

    /// How the picture's R'G'B' is encoded as Y'CbCr, if it is: ASS
    /// colors are carried into it from the encoding their script's YCbCr
    /// Matrix names.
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
    lines: Vec<Rc<WrappedLine>>,
    /// The same lines in the edge color, if there is an edge.
    edges: Vec<Rc<WrappedLine>>,
    height: f32,
}

/// The sizes text is drawn at.
struct Metrics {
    font_size: f32,
    line_height: f32,
    wrap_width: f32,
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
    window: &mut Window,
) -> Vec<TextMark> {
    let (styled, plain): (Vec<&Text>, Vec<&Text>) = cues
        .iter()
        .flat_map(|cue| &cue.texts)
        .partition(|text| style.file_styles && text.styled.is_some());
    let mut marks = plain_marks(&plain, style, family, place, window);
    marks.extend(styled::styled_marks(
        &styled, style.size, family, place, places, window,
    ));
    marks
}

/// Lay out `texts` in `place` as `style` says.
fn plain_marks(
    texts: &[&Text],
    style: &SubtitleStyle,
    family: &SharedString,
    place: &TextPlace,
    window: &mut Window,
) -> Vec<TextMark> {
    let area = place.area;
    let (left, top) = (f32::from(area.left()), f32::from(area.top()));
    let (width, height) = (f32::from(area.size.width), f32::from(area.size.height));
    let font_size = (f32::from(place.visible.size.height) * FONT_SIZE)
        .clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
        * style.size;
    let metrics = Metrics {
        font_size,
        line_height: font_size * LINE_HEIGHT,
        wrap_width: width * WRAP_WIDTH,
    };
    let text_color: Hsla = rgb(style.color.0).into();
    let edge_color = Hsla::from(rgb(style.edge_color.0)).opacity(EDGE_OPACITY);

    let blocks: Vec<Block> = texts
        .iter()
        .map(|text| {
            let lines = shape(text, text_color, &metrics, family, style, window);
            let edges = match style.edge {
                SubtitleEdge::None => Vec::new(),
                SubtitleEdge::Outline | SubtitleEdge::Shadow => {
                    shape(text, edge_color, &metrics, family, style, window)
                }
            };
            let height = lines
                .iter()
                .map(|line| f32::from(line.size(px(metrics.line_height)).height))
                .sum();
            Block {
                placement: text.placement,
                lines,
                edges,
                height,
            }
        })
        .collect();
    let mut marks = Vec::new();
    if blocks.is_empty() {
        return marks;
    }

    let offset = (height * style.position).max(MIN_BOTTOM);
    let mut bottom = top + height - offset;
    if let Some(controls_top) = place.controls_top {
        let above_controls = controls_top - px(font_size * ABOVE_CONTROLS);
        bottom = bottom.min(f32::from(above_controls));
    }

    let x = left + (width - metrics.wrap_width) / 2.0;
    let edge_offsets: &[(f32, f32)] = match style.edge {
        SubtitleEdge::None => &[],
        SubtitleEdge::Outline => &OUTLINE,
        SubtitleEdge::Shadow => &SHADOW,
    };
    let edge_width = (font_size * EDGE_WIDTH).max(1.0);
    let background = Hsla::from(rgb(style.background.0)).opacity(style.background_opacity);
    let line_height = px(metrics.line_height);
    let line_mark = |line: &Rc<WrappedLine>, (x, y): (f32, f32)| TextMark::Line {
        line: line.clone(),
        area: Bounds {
            origin: point(px(x), px(y)),
            size: size(px(metrics.wrap_width), line.size(line_height).height),
        },
        line_height,
        align: TextAlign::Center,
        lowered: px(0.),
    };
    for placement in [Placement::Top, Placement::Middle, Placement::Bottom] {
        let blocks: Vec<&Block> = blocks.iter().filter(|b| b.placement == placement).collect();
        let total: f32 = blocks.iter().map(|b| b.height).sum();
        let mut y = match placement {
            Placement::Top => top + offset,
            Placement::Middle => top + (height - total) / 2.0,
            Placement::Bottom => bottom - total,
        };
        for block in blocks {
            for (i, line) in block.lines.iter().enumerate() {
                if style.background_opacity > 0.0 {
                    marks.extend(backgrounds(line, x, y, &metrics, background));
                }
                if let Some(edge) = block.edges.get(i) {
                    for (dx, dy) in edge_offsets {
                        marks.push(line_mark(edge, (x + dx * edge_width, y + dy * edge_width)));
                    }
                }
                marks.push(line_mark(line, (x, y)));
                y += f32::from(line.size(line_height).height);
            }
        }
    }
    marks
}

/// A box behind each row a line of text wrapped into, but empty ones.
fn backgrounds(
    line: &WrappedLine,
    x: f32,
    y: f32,
    metrics: &Metrics,
    color: Hsla,
) -> impl Iterator<Item = TextMark> {
    let padding = metrics.font_size * BACKGROUND_PADDING;
    let (wrap_width, line_height) = (metrics.wrap_width, metrics.line_height);
    let radius = px(metrics.font_size * BACKGROUND_RADIUS);
    row_widths(line)
        .into_iter()
        .enumerate()
        .filter(|(_, width)| *width > 0.0)
        .map(move |(row, width)| TextMark::Background {
            bounds: Bounds {
                origin: point(
                    px(x + (wrap_width - width) / 2.0 - padding),
                    px(y + row as f32 * line_height),
                ),
                size: size(px(width + 2.0 * padding), px(line_height)),
            },
            radius,
            color,
        })
}

/// How wide each row of a wrapped line is, measured as gpui centers them:
/// from the first glyph of a row to the first glyph of the next.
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
    edges
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).max(0.0))
        .collect()
}

fn shape(
    text: &Text,
    color: Hsla,
    metrics: &Metrics,
    family: &SharedString,
    style: &SubtitleStyle,
    window: &mut Window,
) -> Vec<Rc<WrappedLine>> {
    let weight = style.weight.value();
    let font = gpui::font(family.clone());
    let runs: Vec<TextRun> = text
        .spans
        .iter()
        .map(|span| TextRun {
            len: span.len,
            font: Font {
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
                ..font.clone()
            },
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        })
        .collect();
    window
        .text_system()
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
