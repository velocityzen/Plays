//! Subtitles painted over a block's picture: text centered near its
//! bottom (or top, or middle, if the cue says), sized to the picture,
//! styled as the settings say (or an ASS or SSA track's script, see
//! [`styled`](crate::render::styled)), and lifted above the controls while they
//! show; bitmaps go where the stream places them on the picture, and turn
//! and crop with it. A clipped line shows only within its rectangle, or
//! only outside it, in bands around it.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    App, Bounds, ContentMask, ContentTransform, Corners, Pixels, SharedString, Window, canvas,
    fill, point, px, size,
};

use crate::cue::CueContent;
use crate::render::layout::{Framing, TextMark, TextPlace, family, text_marks};
use crate::style::{SubtitleArea, SubtitleStyle};

/// How the block around the subtitles is laid out, and how they look.
pub struct Layout {
    /// How the picture shows, which is fitted to the block.
    pub framing: Option<Box<dyn Framing>>,
    /// The picture fills the block (cropped) rather than fitting in it.
    pub cover: bool,
    /// How tall the controls are at the bottom of the block.
    pub controls_height: Pixels,
    /// The controls show whether or not the mouse is over the block.
    pub controls_pinned: bool,
    pub mouse_in_window: bool,
    /// The font when the style doesn't name one.
    pub font: SharedString,
    pub style: SubtitleStyle,
}

/// An element covering the block that draws `cues`.
pub fn overlay(cues: Vec<Arc<CueContent>>, layout: Layout) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| paint(&cues, &layout, bounds, window, cx),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

pub(crate) fn paint(
    cues: &[Arc<CueContent>],
    layout: &Layout,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let framing = layout.framing.as_deref();
    let picture = framing.map_or(bounds, |framing| framing.fit(bounds, layout.cover));
    // Cropped away with the picture.
    window.with_content_mask(Some(ContentMask { bounds: picture }), |window| {
        for bitmap in cues.iter().flat_map(|cue| &cue.bitmaps) {
            let ([x, y, width, height], content) = framing
                .map_or((bitmap.rect, ContentTransform::IDENTITY), |framing| {
                    framing.place(bitmap.rect)
                });
            let rect = Bounds {
                origin: point(
                    picture.origin.x + picture.size.width * x,
                    picture.origin.y + picture.size.height * y,
                ),
                size: size(picture.size.width * width, picture.size.height * height),
            };
            let image = bitmap.image.render_image();
            let _ = window.paint_image_with_content(
                rect,
                Corners::default(),
                0.,
                image,
                0,
                false,
                content,
            );
        }
    });

    let style = layout.style.clamped();
    // Text is sized by the part of the picture that is in the block, and
    // goes on it or anywhere in the block.
    let visible = picture.intersect(&bounds);
    let area = match style.area {
        SubtitleArea::Picture => visible,
        SubtitleArea::Block => bounds,
    };
    let controls_showing = layout.controls_pinned
        || (layout.mouse_in_window && bounds.contains(&window.mouse_position()));
    let place = TextPlace {
        picture,
        framing,
        visible,
        area,
        controls_top: controls_showing.then(|| bounds.bottom() - layout.controls_height),
    };
    let family = family(&style, &layout.font);
    let window_bounds = Bounds {
        origin: point(px(0.), px(0.)),
        size: window.viewport_size(),
    };
    for mark in &text_marks(cues, &style, &family, &place, window) {
        paint_mark(mark, window_bounds, window, cx);
    }
}

/// Paint `mark`; what's clipped to show outside a rectangle shows in the
/// rest of `window_bounds`.
fn paint_mark(mark: &TextMark, window_bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    match mark {
        TextMark::Background {
            bounds,
            radius,
            color,
        } => window.paint_quad(fill(*bounds, *color).superellipse(*radius)),
        TextMark::Line {
            line,
            area,
            line_height,
            align,
        } => {
            let _ = line.paint(area.origin, *line_height, *align, Some(*area), window, cx);
        }
        TextMark::Clipped {
            bounds,
            inverse,
            marks,
        } => {
            for mask in masks(*bounds, *inverse, window_bounds) {
                window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
                    for mark in marks {
                        paint_mark(mark, window_bounds, window, cx);
                    }
                });
            }
        }
    }
}

/// Where what's clipped to `inner` shows: within it, or (`inverse`) in
/// the rest of `outer`, the bands above and below it, as wide as `outer`,
/// and those beside it, as tall as `inner`; those with nothing in them
/// left out.
pub(crate) fn masks(
    inner: Bounds<Pixels>,
    inverse: bool,
    outer: Bounds<Pixels>,
) -> Vec<Bounds<Pixels>> {
    if !inverse {
        return vec![inner];
    }
    let (left, right) = (outer.left(), outer.right());
    let (top, bottom) = (outer.top(), outer.bottom());
    let inner_top = inner.top().clamp(top, bottom);
    let inner_bottom = inner.bottom().clamp(inner_top, bottom);
    let inner_left = inner.left().clamp(left, right);
    let inner_right = inner.right().clamp(inner_left, right);
    [
        (point(left, top), point(right, inner_top)),
        (point(left, inner_bottom), point(right, bottom)),
        (point(left, inner_top), point(inner_left, inner_bottom)),
        (point(inner_right, inner_top), point(right, inner_bottom)),
    ]
    .into_iter()
    .map(|(from, to)| Bounds::from_corners(from, to))
    .filter(|band| band.size.width > px(0.) && band.size.height > px(0.))
    .collect()
}

#[cfg(test)]
#[path = "tests/paint.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/paint_properties.rs"]
mod properties;
