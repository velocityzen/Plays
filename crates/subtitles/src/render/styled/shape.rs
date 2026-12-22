//! Lines shaped as their scripts say, at the size the picture shows their
//! canvases at: each run of letters in its own font and size, stretched
//! and set apart, and the spaces of drawings as wide as they're drawn.

use std::borrow::Cow;
use std::iter;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use gpui::{
    Bounds, Font, FontFeatures, FontStyle, FontWeight, LineLayout, Pixels, ShapedGlyph, ShapedRun,
    SharedString, TextRun, WindowTextSystem, WrappedLine, WrappedLineLayout, point, px, rgba,
};

use super::wrap::{extent, rows_of, wrap_width};
use super::{
    Color, Face, Line, PLAIN, Sized, Sizing, align, carried, cut_of, fill_of, outline_of, sized,
    swept,
};
use crate::ass::Edge;
use crate::cue::{Blank, BorderStyle, Fonts, Span, Styled, Text};
use crate::render::layout::TextPlace;
use crate::ycbcr::YCbCr;

/// A font's features, as libass shapes letters: kerned or not, then, for
/// letters spaced apart, without ligatures.
pub(super) static FEATURES: LazyLock<[[FontFeatures; 2]; 2]> = LazyLock::new(|| {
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
pub(super) fn on_picture(styled: &Styled, place: &TextPlace, (x, y): (f32, f32)) -> (f32, f32) {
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
        .map(|span| {
            let size = span.look.map_or(styled.size, |look| look.size);
            sizing((span.font, size), styled, fonts, tallest)
        })
        .collect()
}

/// How what's in the `font`th of a line's fonts and `size` tall in the
/// script of `styled`, the line, is sized, as `sizings` size its spans.
fn sizing((font, size): (u8, f32), styled: &Styled, fonts: &[usize], tallest: f32) -> Sizing {
    let scale = size / styled.size;
    Sizing {
        face: fonts.get(usize::from(font)).copied().unwrap_or(0),
        scale: if scale.is_nan() {
            1.0
        } else {
            scale.clamp(1e-3, tallest.max(1.0))
        },
    }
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

pub(super) fn shape<'a>(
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
    let blanks: Vec<(Blank, Sizing)> = styled
        .blanks
        .iter()
        .map(|&blank| {
            let of = (blank.font, blank.size);
            (blank, sizing(of, styled, &fonts, tallest / line_height))
        })
        .collect();
    let stretches = stretches(text, []);
    let (drawings, widths) = drawings_of(styled, &stretches, scale);
    let wrap_width = wrap_width(styled, place, across);
    let ycbcr = ycbcr_of(styled, place);
    let borders @ (x, y) = border_scale(styled, place);
    let outline = [styled.outline[0] * x, styled.outline[1] * y];
    let shadow = [styled.shadow[0] * x, styled.shadow[1] * y];
    let sized = (&faces[..], &sizings[..], line_height);
    let ([fills, outlines, shadows, sung, cuts], starts, glyph_widths) = colored_rows(
        text,
        (styled, place),
        sized,
        (font_size, across * size, ycbcr),
        (&widths, wrap_width),
        (outline, shadow),
        text_system,
    );
    let inks = if sweeping(text) {
        inks(text, (&fills, &starts), sized, text_system)
    } else {
        Vec::new()
    };
    let extent = extent(&fills, wrap_width, align(styled.alignment));
    let heights = row_heights(text, (&fills, &starts), (&drawings, &blanks), sized);
    let height = heights.iter().map(|(_, tall)| tall).sum();
    let around = around(text, (&fills, &starts), &styled.blanks, borders);
    Some(Line {
        text,
        styled,
        fills,
        outlines,
        shadows,
        sung,
        cuts,
        starts,
        glyph_widths,
        inks,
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
        around,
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

/// A line's rows in its fills, in its outline's and shadow's colors, in its
/// fills for karaoke sweeps, and in what they cut out of its outline.
type Colored = [Vec<Rc<WrappedLine>>; 5];

/// The rows of `text`, a line of `styled` in `place`, wrapped within
/// `wrap_width`, its letters sized in `faces` as `sizings` say, its line's
/// `line_height` pixels tall at `font_size`, set apart `per_unit` pixels a
/// unit of its script, its colors carried as `ycbcr` says, and the spaces
/// of its drawings as wide as `widths` say: in its fills; in its outline's
/// and shadow's colors, if they're drawn as text, `outline` wide and
/// `shadow` off it; in its fills for karaoke sweeps part way through; and
/// in what they cut out of its outline drawn as one shape, if they do. And
/// where in `text` each row starts, and how wide each glyph of each row is
/// on its own, where its letters are set apart.
fn colored_rows(
    text: &Text,
    (styled, place): (&Styled, &TextPlace),
    (faces, sizings, line_height): (&[Face], &[Sizing], f32),
    (font_size, per_unit, ycbcr): (f32, f32, Option<(YCbCr, YCbCr)>),
    (widths, wrap_width): (&[(usize, f32)], f32),
    (outline, shadow): ([f32; 2], [f32; 2]),
    text_system: &WindowTextSystem,
) -> (Colored, Vec<usize>, Vec<Vec<f32>>) {
    let advances = advances(text, (faces, sizings), (line_height, font_size));
    let spacings = spacings(text, per_unit);
    // Its spans', by their indices, as `sizings` are.
    let font_of = |span: usize| &sized(faces, sizings[span], line_height).0.font;
    let ordered = !styled.one_paragraph && text.text.contains(right_to_left);
    // Each part between line breaks, in a row of its own unless it's to
    // wrap, in which case each row is shaped on its own.
    let shape_range = |range: Range<usize>, color: Color, text_system: &WindowTextSystem| {
        let runs = runs(text, range.clone(), (&font_of, ycbcr), color);
        shape_rows(
            text,
            range,
            (px(font_size), &runs, ordered),
            (&advances, &spacings),
            widths,
            text_system,
        )
    };
    let (parts, part_widths): (Vec<_>, Vec<_>) =
        shape_range(0..text.text.len(), fill_of, text_system)
            .into_iter()
            .unzip();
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
    let border_style = styled.border_style;
    let (fills, glyph_widths) = if wrapped {
        shaped(fill_of, text_system).into_iter().unzip()
    } else {
        (parts, part_widths)
    };
    let shaped_if = |shown: bool, color: Color, text_system: &WindowTextSystem| {
        if shown {
            let rows = shaped(color, text_system).into_iter();
            rows.map(|(row, _)| row).collect()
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
    let cuts = shaped_if(cutting, cut_of, text_system);
    ([fills, outlines, shadows, sung, cuts], starts, glyph_widths)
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
/// letters at its top. One without letters is as tall as the `blanks` it
/// has make it, half that if it has no spaces: none if it has nothing, as
/// after a line's last break.
fn row_heights(
    text: &Text,
    (fills, starts): (&[Rc<WrappedLine>], &[usize]),
    (drawings, blanks): (&[Sized], &[(Blank, Sizing)]),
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
            if row.is_empty() {
                return (
                    0.0,
                    blank_height(part_at(text, start), blanks, (faces, line_height)),
                );
            }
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

/// Which of `text`'s parts between line breaks what's at `at` is in, from
/// 0.
fn part_at(text: &Text, at: usize) -> usize {
    text.text[..at].matches('\n').count()
}

/// How tall the row without letters that's the `part`th between its line's
/// breaks is, as libass has it: as its tallest font of `blanks` in `faces`,
/// its line's letters `line_height` pixels tall, or half that if all it has
/// is its line break; nothing without that either.
fn blank_height(
    part: usize,
    blanks: &[(Blank, Sizing)],
    (faces, line_height): (&[Face], f32),
) -> f32 {
    let (mut above, mut below, mut spaced) = (0.0_f32, 0.0_f32, false);
    for (blank, sizing) in blanks.iter().filter(|(blank, _)| blank.part == part) {
        let (face, font_size) = sized(faces, *sizing, line_height);
        let [.., win_ascent, win_descent] = face.metrics;
        above = above.max(font_size * win_ascent);
        below = below.max(font_size * win_descent);
        spaced |= blank.space;
    }
    (above + below) * if spaced { 1.0 } else { 0.5 }
}

/// How far around `text` its outlines go, `borders` pixels a unit of them
/// across and down, as libass keeps lines apart by: on each side as wide as
/// its widest, above it as its first row's, and below it as its last's, its
/// rows shaped as `fills`, from `starts` in its bytes; those of `blanks` in
/// its rows without letters.
fn around(
    text: &Text,
    (fills, starts): (&[Rc<WrappedLine>], &[usize]),
    blanks: &[Blank],
    borders: (f32, f32),
) -> [f32; 3] {
    let widest = |[x, y]: [f32; 2], [across, down]: [f32; 2]| [x.max(across), y.max(down)];
    let rows = fills.iter().zip(starts).filter_map(|(fill, &start)| {
        let row = start..start + fill.text.len();
        if row.is_empty() {
            let part = part_at(text, start);
            let blanks = blanks.iter().filter(|blank| blank.part == part);
            return blanks.map(|blank| blank.outline_width).reduce(widest);
        }
        let mut end = 0;
        text.spans
            .iter()
            .filter(|span| {
                let from = end;
                end += span.len;
                from < row.end && row.start < end
            })
            .map(|span| span.look.unwrap_or(PLAIN).outline_width)
            .reduce(widest)
    });
    let mut around = None;
    for [across, down] in rows {
        let [beside, above, _] = around.unwrap_or([0.0_f32, down, down]);
        around = Some([beside.max(across), above, down]);
    }
    let [beside, above, below] = around.unwrap_or_default();
    [beside * borders.0, above * borders.1, below * borders.1]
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

/// The rows of `text` within `range`, between its line breaks, shaped at
/// `font_size` in `runs`, those with letters from right to left in the order
/// of their runs if they're `ordered`; their letters as much wider as
/// `stretches` say, for how they're stretched and how big they are, then set
/// apart as `spacings` say, and the spaces of its drawings as wide as
/// `widths` say; and, where they're set apart, how wide each of their glyphs
/// is on its own.
fn shape_rows(
    text: &Text,
    range: Range<usize>,
    (font_size, runs, ordered): (Pixels, &[TextRun], bool),
    (stretches, spacings): (&Stretches, &[(usize, f32)]),
    widths: &[(usize, f32)],
    text_system: &WindowTextSystem,
) -> Vec<(Rc<WrappedLine>, Vec<f32>)> {
    let mut from = range.start;
    let whole = range.start;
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
                    let row = if ordered && row.text.contains(right_to_left) {
                        let runs = runs_of(runs, at - whole, &row.text, |index| {
                            let index = at + index;
                            // A letter set apart, or a drawing, is a run.
                            spacing_at(spacings, index) != 0.0
                                || widths.iter().any(|&(drawn, _)| drawn == index)
                        });
                        in_order(row, font_size, &runs, text_system)
                    } else {
                        row
                    };
                    let row = stretched(row, at, stretches);
                    let (row, own) = if spacings.is_empty() {
                        (row, Vec::new())
                    } else {
                        let drawn = widened(row.clone(), at, widths);
                        let own = own_widths(&drawn.unwrapped_layout);
                        (spaced_apart(row, at, spacings), own)
                    };
                    (Rc::new(widened(row, at, widths)), own)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Those of `runs` in `row`, which starts `from` bytes into their text, and
/// where each starts in it, those `apart` at a letter, by where it is in the
/// row, cut into ones of a letter each, with the marks on it.
fn runs_of(
    runs: &[TextRun],
    from: usize,
    row: &str,
    apart: impl Fn(usize) -> bool,
) -> Vec<(usize, TextRun)> {
    let mut within = Vec::with_capacity(runs.len());
    let mut end = 0;
    for run in runs {
        let start = end;
        end += run.len;
        let (mut at, end) = (
            start.max(from) - from,
            end.min(from + row.len()).saturating_sub(from),
        );
        while at < end {
            // As far as the next letter, if it's apart or this one is.
            let to = row[at..end]
                .char_indices()
                .skip(1)
                .find(|&(next, c)| !combining(c) && (apart(at) || apart(at + next)))
                .map_or(end, |(next, _)| at + next);
            within.push((
                at,
                TextRun {
                    len: to - at,
                    ..run.clone()
                },
            ));
            at = to;
        }
    }
    within
}

/// Goes before a run for it to be laid out from left to right, whatever it
/// starts with: a left-to-right mark, as wide as nothing.
const LEFT_TO_RIGHT: &str = "\u{200e}";

/// `row` with its `runs`, each from where it is in its text, one after the
/// other from left to right, the letters in each going the way they do
/// after each other, as VSFilter and libass lay them out. Left as it is
/// where one can't be shaped.
fn in_order(
    mut row: WrappedLine,
    font_size: Pixels,
    runs: &[(usize, TextRun)],
    text_system: &WindowTextSystem,
) -> WrappedLine {
    let mark = LEFT_TO_RIGHT.len();
    let (mut shaped, mut width) = (Vec::new(), px(0.0));
    let (mut ascent, mut descent) = (row.unwrapped_layout.ascent, row.unwrapped_layout.descent);
    for (at, run) in runs {
        let text = format!("{LEFT_TO_RIGHT}{}", &row.text[*at..at + run.len]);
        let run = TextRun {
            len: text.len(),
            ..run.clone()
        };
        let Some(line) = text_system
            .shape_text(text.into(), font_size, &[run], None, None)
            .ok()
            .and_then(|mut lines| lines.pop())
        else {
            return row;
        };
        let layout = &line.unwrapped_layout;
        shaped.extend(layout.runs.iter().filter_map(|run| {
            let glyphs: Vec<ShapedGlyph> = run
                .glyphs
                .iter()
                .filter(|glyph| glyph.index >= mark)
                .map(|glyph| ShapedGlyph {
                    index: at + glyph.index - mark,
                    position: glyph.position + point(width, px(0.0)),
                    ..glyph.clone()
                })
                .collect();
            (!glyphs.is_empty()).then_some(ShapedRun {
                font_id: run.font_id,
                glyphs,
            })
        }));
        width += layout.width;
        (ascent, descent) = (ascent.max(layout.ascent), descent.max(layout.descent));
    }
    let unwrapped = LineLayout {
        font_size,
        width,
        ascent,
        descent,
        runs: shaped,
        len: row.unwrapped_layout.len,
    };
    let layout: &mut Arc<WrappedLineLayout> = &mut row;
    *layout = Arc::new(WrappedLineLayout {
        unwrapped_layout: Arc::new(unwrapped),
        wrap_boundaries: Default::default(),
        wrap_width: None,
    });
    row
}

/// `c` is of a script that goes from right to left, or makes what's after it
/// go that way.
fn right_to_left(c: char) -> bool {
    matches!(
        u32::from(c),
        0x590..=0x8ff
            | 0x200f
            | 0x202b
            | 0x202e
            | 0x2067
            | 0xfb1d..=0xfdff
            | 0xfe70..=0xfeff
            | 0x10800..=0x10fff
            | 0x1e800..=0x1efff
    )
}

/// How wide each of `layout`'s glyphs is on its own, in order: from where
/// it starts to where the next does, the last to its end.
fn own_widths(layout: &LineLayout) -> Vec<f32> {
    let starts = layout
        .runs
        .iter()
        .flat_map(|run| &run.glyphs)
        .map(|glyph| f32::from(glyph.position.x));
    let ends = starts.clone().skip(1).chain([f32::from(layout.width)]);
    starts.zip(ends).map(|(start, end)| end - start).collect()
}

/// How far on from where it starts the ink of each glyph of `text`'s rows
/// is, back if it's less than 0, as wide as it's stretched; none if it has
/// none: the rows are shaped as `fills`, from `starts` in its bytes, its
/// spans in `faces` as `sizings` size them, its line's letters
/// `line_height` pixels tall.
fn inks(
    text: &Text,
    (fills, starts): (&[Rc<WrappedLine>], &[usize]),
    (faces, sizings, line_height): (&[Face], &[Sizing], f32),
    text_system: &WindowTextSystem,
) -> Vec<Vec<Option<f32>>> {
    let mut end = 0;
    let spans: Vec<(usize, f32, f32)> = text
        .spans
        .iter()
        .zip(sizings.iter().copied().chain(iter::repeat(Sizing::LINE)))
        .map(|(span, sizing)| {
            end += span.len;
            let stretch = span.look.map_or(1.0, |look| look.turn.stretch);
            (end, sized(faces, sizing, line_height).1, stretch)
        })
        .collect();
    let ink = |font_id, at: usize, id| {
        let &(_, font_size, stretch) = spans.get(spans.partition_point(|&(end, ..)| end <= at))?;
        let bounds = text_system.glyph_bounds(font_id, px(font_size), id)?;
        Some(f32::from(bounds.left()) * stretch)
    };
    fills
        .iter()
        .zip(starts)
        .map(|(fill, start)| {
            let runs = fill.unwrapped_layout.runs.iter();
            runs.flat_map(|run| run.glyphs.iter().map(|glyph| (run.font_id, glyph)))
                .map(|(font_id, glyph)| ink(font_id, start + glyph.index, glyph.id))
                .collect()
        })
        .collect()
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

/// How far apart `spacings` set what's at `at` from what's after it.
fn spacing_at(spacings: &[(usize, f32)], at: usize) -> f32 {
    let span = spacings.partition_point(|&(end, _)| end <= at);
    spacings.get(span).map_or(0.0, |&(_, spacing)| spacing)
}

/// `line` with its letters spaced apart as libass spaces them: each of its
/// glyphs' clusters as much further on as those before it are spaced from
/// what follows, and the line as much wider as all of them are, the last
/// too: narrower than nothing where they're set back further than they're
/// wide. Its text starts `from` bytes into its line's, which `spacings`
/// are of.
fn spaced_apart(mut line: WrappedLine, from: usize, spacings: &[(usize, f32)]) -> WrappedLine {
    let layout = &line.unwrapped_layout;
    let (mut shift, mut after) = (0.0, 0.0);
    let mut cluster = None;
    let mut runs = Vec::with_capacity(layout.runs.len());
    for run in &layout.runs {
        let mut glyphs = Vec::with_capacity(run.glyphs.len());
        for glyph in &run.glyphs {
            if starts_cluster(&line.text, glyph.index, cluster) {
                shift += after;
                after = spacing_at(spacings, from + glyph.index);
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
        width: layout.width + px(shift + after),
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
/// follows each moved on by as much as it's wider than its space and how
/// far that's set apart, as libass sets no drawing apart, and the line as
/// much wider. Its text starts `from` bytes into its line's, which
/// `widths` are of: where each drawing is, and how wide.
fn widened(mut line: WrappedLine, from: usize, widths: &[(usize, f32)]) -> WrappedLine {
    let row = from..from + line.text.len();
    if !widths.iter().any(|(at, _)| row.contains(at)) {
        return line;
    }
    let layout = &line.unwrapped_layout;
    // How far on each glyph is moved, by the drawings before it.
    let mut shift = 0.0;
    let mut spaces = own_widths(layout).into_iter();
    let runs = layout
        .runs
        .iter()
        .map(|run| ShapedRun {
            font_id: run.font_id,
            glyphs: run
                .glyphs
                .iter()
                .zip(&mut spaces)
                .map(|(glyph, space)| {
                    let position = point(glyph.position.x + px(shift), glyph.position.y);
                    let drawn = widths.iter().find(|(at, _)| *at == from + glyph.index);
                    shift += drawn.map_or(0.0, |(_, width)| width - space);
                    ShapedGlyph {
                        position,
                        ..glyph.clone()
                    }
                })
                .collect(),
        })
        .collect();
    let widened = LineLayout {
        font_size: layout.font_size,
        width: layout.width + px(shift),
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

/// Whether the glyph of what's at `index` in `text`, a row's, starts a
/// cluster, after the one of what's at `before`: it's of another letter,
/// and no mark on that one.
pub(super) fn starts_cluster(text: &str, index: usize, before: Option<usize>) -> bool {
    // The letter each is, or is a mark on: from right to left, a letter's
    // marks go before it.
    let letter = |index: usize| {
        let is_letter = |&(_, c): &(usize, char)| !combining(c);
        let own = text[index..].char_indices().next().filter(is_letter);
        own.map(|_| index).or_else(|| {
            text[..index]
                .char_indices()
                .rev()
                .find(is_letter)
                .map(|(at, _)| at)
        })
    };
    before.is_none_or(|before| before != index && letter(before) != letter(index))
}

/// `c` goes on the letter before it, in the same cluster: a mark of any
/// script, or a point of Hebrew's or Arabic's.
fn combining(c: char) -> bool {
    matches!(
        u32::from(c),
        0x300..=0x36f
            | 0x591..=0x5bd
            | 0x5bf
            | 0x5c1..=0x5c2
            | 0x5c4..=0x5c5
            | 0x5c7
            | 0x610..=0x61a
            | 0x64b..=0x65f
            | 0x670
            | 0x6d6..=0x6dc
            | 0x6df..=0x6e4
            | 0x6e7..=0x6e8
            | 0x6ea..=0x6ed
            | 0x1ab0..=0x1aff
            | 0x1dc0..=0x1dff
            | 0x20d0..=0x20ff
            | 0xfe20..=0xfe2f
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
pub(super) const CURVE_TOLERANCE: f32 = 0.1;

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

#[cfg(test)]
#[path = "tests/shape.rs"]
mod tests;
