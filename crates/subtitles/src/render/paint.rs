//! Subtitles painted over a block's picture: text centered near its
//! bottom (or top, or middle, if the cue says), sized to the picture,
//! styled as the settings say (or an ASS or SSA track's script, see
//! [`styled`](crate::render::styled)), and lifted above the controls while they
//! show; bitmaps go where the stream places them on the picture, a PGS
//! canvas fitted to its height, past its sides where the canvas is the
//! wider, and turn and crop with it, those at the bottom rising to where
//! text at the bottom goes, as far as the lowest must. A clipped line shows only within its
//! rectangle, or only outside it, in bands around it; within its drawing,
//! or outside it, as much as gpui's shaders find it covers each pixel. A
//! turned line is drawn through its projections, the edges of its boxes,
//! clips and drawings mapped through them. Text is laid out again only
//! when what it's laid out for changes, and kept from frame to frame; when
//! only what shows changes, an ASS or SSA track's lines keep their places.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    Blur, Bounds, ContentMask, ContentTransform, Corners, DevicePixels, ElementId,
    OffscreenRenderer, Painter, Pixels, Point, Projection, ScenePainter, SharedString, TextSystem,
    Window, WindowTextSystem, canvas, fill, point, px, size,
};

use crate::cue::{Bitmap, CueContent, Showing};
use crate::render::layout::{
    Framing, TextMark, TextPlace, family, font_size, lift, lowest, text_marks,
};
use crate::render::styled::Places;
use crate::render::theme::TEXT_HEIGHT;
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
pub fn overlay(cues: Showing, layout: Layout) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| paint(&cues, &layout, bounds, window),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

fn paint(cues: &Showing, layout: &Layout, bounds: Bounds<Pixels>, window: &mut Window) {
    let framing = layout.framing.as_deref();
    let picture = framing.map_or(bounds, |framing| framing.fit(bounds, layout.cover));
    // Text is sized by the part of the picture that is in the block, and
    // goes on it or anywhere in the block.
    let visible = picture.intersect(&bounds);
    let area = match layout.style.area {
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
        as_shapes: window.draws_shapes(),
    };

    let bitmaps = bitmaps_placed(cues, &layout.style, &place);
    if !bitmaps.is_empty() {
        let shown = bitmap_bounds(picture, bounds, framing);
        window.with_content_mask(Some(ContentMask { bounds: shown }), |window| {
            for (bitmap, rect, content) in bitmaps {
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
    }
    let window_bounds = Bounds {
        origin: point(px(0.), px(0.)),
        size: window.viewport_size(),
    };
    window.with_global_id(ElementId::Name("subtitles".into()), |id, window| {
        window.with_element_state(id, |laid: Option<Laid>, window| {
            let laid = Laid::kept(laid, cues, layout, &place, window);
            for mark in &laid.marks {
                paint_mark(mark, window_bounds, None, window);
            }
            ((), laid)
        });
    });
}

/// What a layout takes from how the picture shows: how big it's decoded
/// when it shows at some size, how many pixels it has, and where three of
/// its corners go.
type Fingerprint = ((f32, f32), Option<(f32, f32)>, [[f32; 2]; 3]);

fn fingerprint(framing: &dyn Framing, picture: Bounds<Pixels>) -> Fingerprint {
    let corner = |x, y| {
        let ([x, y, ..], _) = framing.place([x, y, 0.0, 0.0]);
        [x, y]
    };
    let corners = [corner(0.0, 0.0), corner(1.0, 0.0), corner(0.0, 1.0)];
    (framing.decoded(picture), framing.pixels(), corners)
}

/// Text laid out, and what for.
struct Laid {
    cues: Showing,
    style: SubtitleStyle,
    font: SharedString,
    /// The picture, the part of it in the block, where the text goes, and
    /// the controls' top.
    place: [Bounds<Pixels>; 3],
    controls_top: Option<Pixels>,
    framing: Option<Fingerprint>,
    marks: Vec<TextMark>,
    /// Where its lines that collide went.
    places: Places,
}

impl Laid {
    /// `cues` laid out, those of their lines that collide where `places`
    /// had them if they still can be.
    fn new(
        cues: &Showing,
        layout: &Layout,
        place: &TextPlace,
        mut places: Places,
        window: &mut Window,
    ) -> Self {
        let style = layout.style.clamped();
        let family = family(&style, &layout.font);
        let marks = text_marks(
            cues,
            &style,
            &family,
            place,
            &mut places,
            window.text_system(),
        );
        Self {
            cues: cues.clone(),
            style: layout.style.clone(),
            font: layout.font.clone(),
            place: [place.picture, place.visible, place.area],
            controls_top: place.controls_top,
            framing: place
                .framing
                .map(|framing| fingerprint(framing, place.picture)),
            marks,
            places,
        }
    }

    /// `laid`, if it's laid out for `cues` in `layout` and `place`; else
    /// they're laid out again, their lines where `laid`'s were if it's
    /// laid out for other cues in the same `layout` and `place`.
    fn kept(
        laid: Option<Self>,
        cues: &Showing,
        layout: &Layout,
        place: &TextPlace,
        window: &mut Window,
    ) -> Self {
        match laid {
            Some(laid) if laid.fits(cues, layout, place) => laid,
            Some(laid) if laid.is_in(layout, place) => {
                Self::new(cues, layout, place, laid.places, window)
            }
            _ => Self::new(cues, layout, place, Places::default(), window),
        }
    }

    /// Whether it's laid out for `cues` in `layout` and `place`.
    fn fits(&self, cues: &Showing, layout: &Layout, place: &TextPlace) -> bool {
        self.shows(cues) && self.is_in(layout, place)
    }

    /// Whether it's laid out for `cues`.
    fn shows(&self, cues: &Showing) -> bool {
        Arc::ptr_eq(&self.cues, cues)
            || (self.cues.len() == cues.len()
                && self
                    .cues
                    .iter()
                    .zip(cues.iter())
                    .all(|(a, b)| Arc::ptr_eq(a, b)))
    }

    /// Whether it's laid out in `layout` and `place`.
    fn is_in(&self, layout: &Layout, place: &TextPlace) -> bool {
        self.place == [place.picture, place.visible, place.area]
            && self.controls_top == place.controls_top
            && self.style == layout.style
            && self.font == layout.font
            && self.framing
                == place
                    .framing
                    .map(|framing| fingerprint(framing, place.picture))
    }
}

/// Paint `mark`, drawn `through` a projection if it's within one; what's
/// clipped to show outside a rectangle shows in the rest of
/// `window_bounds`. Through a projection, gpui draws glyphs where they show,
/// and boxes, rectangles and drawings are mapped through it: a box as a
/// quad around where it shows, clipped to that.
fn paint_mark<P: Painter>(
    mark: &TextMark,
    window_bounds: Bounds<Pixels>,
    through: Option<&Projection>,
    window: &mut P,
) {
    let paint_all = |marks: &[TextMark], through, window: &mut P| {
        for mark in marks {
            paint_mark(mark, window_bounds, through, window);
        }
    };
    match mark {
        TextMark::Background {
            bounds,
            radius,
            color,
        } => match through {
            None => window.paint_quad(fill(*bounds, *color).superellipse(*radius)),
            Some(projection) => {
                let corners = corners(*bounds).map(|corner| projected(projection, corner));
                let (least, most) = corners
                    .iter()
                    .fold((corners[0], corners[0]), |(least, most), at| {
                        (least.min(at), most.max(at))
                    });
                window.with_clip_shape(edges(corners), false, |window| {
                    window.paint_quad(fill(Bounds::from_corners(least, most), *color));
                });
            }
        },
        TextMark::Line {
            line,
            area,
            line_height,
            align,
            lowered,
        } => {
            let origin = area.origin + point(px(0.), *lowered);
            let _ = line.paint_into(origin, *line_height, *align, Some(*area), window);
        }
        TextMark::Clipped {
            bounds,
            inverse,
            marks,
        } => match through {
            None => {
                for mask in masks(*bounds, *inverse, window_bounds) {
                    window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
                        paint_all(marks, through, window);
                    });
                }
            }
            Some(projection) => {
                let corners = corners(*bounds).map(|corner| projected(projection, corner));
                window.with_clip_shape(edges(corners), *inverse, |window| {
                    paint_all(marks, through, window);
                });
            }
        },
        TextMark::Shaped {
            edges,
            inverse,
            marks,
        } => {
            let at = |[x, y]: [f32; 2]| match through {
                None => point(px(x), px(y)),
                Some(projection) => projected(projection, [x, y]),
            };
            let edges = edges.iter().map(|&[from, to]| [at(from), at(to)]);
            window.with_clip_shape(edges, *inverse, |window| {
                paint_all(marks, through, window);
            });
        }
        TextMark::Shape { marks, grown, cut } => {
            paint_shape(
                (marks, *grown, cut),
                Blur::default(),
                window,
                |marks, window| {
                    paint_all(marks, through, window);
                },
            );
        }
        TextMark::Transformed { projection, marks } => {
            let within = through.map_or(*projection, |outer| outer.after(projection));
            window.with_projection(*projection, |window| {
                paint_all(marks, Some(&within), window);
            });
        }
        // A shape blurred is grown, cut out and blurred at once.
        TextMark::Blurred { blur, marks } => match marks.as_slice() {
            [TextMark::Shape { marks, grown, cut }] => {
                paint_shape((marks, *grown, cut), *blur, window, |marks, window| {
                    paint_all(marks, through, window);
                });
            }
            _ => window.with_blur(*blur, |window| paint_all(marks, through, window)),
        },
    }
}

/// Paint `marks` as one shape, `grown` by an ellipse as wide across and
/// down, cut out by `cut`, blurred as `blur` says, each with `paint_all`.
fn paint_shape<P: Painter>(
    (marks, [across, down], cut): (&[TextMark], [f32; 2], &[TextMark]),
    blur: Blur,
    window: &mut P,
    mut paint_all: impl FnMut(&[TextMark], &mut P),
) {
    window.with_shape([px(across), px(down)], blur, |window, cutting| {
        paint_all(if cutting { cut } else { marks }, window);
    });
}

/// A painter for subtitles drawn over a picture `pixels` big with no
/// window, by `renderer`: a block `TEXT_HEIGHT` pixels tall, as wide as
/// the picture is for that, at the scale of its pixels; its glyphs laid out
/// by `text_system`.
pub fn picture_painter(
    renderer: &OffscreenRenderer,
    text_system: Arc<TextSystem>,
    (width, height): (u32, u32),
) -> ScenePainter {
    let size = size(DevicePixels(width as i32), DevicePixels(height as i32));
    renderer.painter(text_system, size, height as f32 / TEXT_HEIGHT)
}

/// Cues laid out over a picture as the player lays them out on a block
/// showing just that picture.
pub struct CueLayout<'a> {
    pub cues: &'a [Arc<CueContent>],
    pub style: &'a SubtitleStyle,
    /// The font when the style names none.
    pub font: &'a SharedString,
    /// How the picture shows, if known.
    pub framing: Option<&'a dyn Framing>,
    /// Where an ASS or SSA track's lines that collide were placed, kept
    /// while they still can be and it's laid out as before.
    pub places: &'a mut Places,
    /// What lays the text out: a window's, or one of its own
    /// (`WindowTextSystem::new`) where there's no window.
    pub text_system: &'a WindowTextSystem,
}

/// Paint `layout`'s cues over a picture filling `painter`: bitmaps where
/// the stream places them, then text.
pub fn paint_cues(layout: CueLayout, painter: &mut impl Painter) {
    let block = Bounds {
        origin: point(px(0.), px(0.)),
        size: painter.viewport_size(),
    };
    for bitmap in layout.cues.iter().flat_map(|cue| &cue.bitmaps) {
        let (rect, content) = bitmap_place(bitmap, block, layout.framing);
        let image = bitmap.image.render_image();
        let _ = painter.paint_image_with_content(
            rect,
            Corners::default(),
            0.,
            image,
            0,
            false,
            content,
        );
    }
    let as_shapes = painter.draws_shapes();
    for mark in &picture_marks(layout, block, as_shapes) {
        paint_mark(mark, block, None, painter);
    }
}

/// The text of `layout`'s cues laid out on `block`, which shows just their
/// picture, as shapes if `as_shapes`.
pub(crate) fn picture_marks(
    layout: CueLayout,
    block: Bounds<Pixels>,
    as_shapes: bool,
) -> Vec<TextMark> {
    let CueLayout {
        cues,
        style,
        font,
        framing,
        places,
        text_system,
    } = layout;
    if block.size.width <= px(0.)
        || block.size.height <= px(0.)
        || cues.iter().all(|cue| cue.texts.is_empty())
    {
        return Vec::new();
    }
    let style = style.clamped();
    let place = TextPlace {
        picture: block,
        framing,
        visible: block,
        area: block,
        controls_top: None,
        as_shapes,
    };
    let family = family(&style, font);
    text_marks(cues, &style, &family, &place, places, text_system)
}

/// The corners of `bounds`, around it in turn.
fn corners(bounds: Bounds<Pixels>) -> [[f32; 2]; 4] {
    let (left, top) = (f32::from(bounds.left()), f32::from(bounds.top()));
    let (right, bottom) = (f32::from(bounds.right()), f32::from(bounds.bottom()));
    [[left, top], [right, top], [right, bottom], [left, bottom]]
}

/// Where `at` shows through `projection`.
fn projected(projection: &Projection, at: [f32; 2]) -> Point<Pixels> {
    let [x, y] = projection.apply(at);
    point(px(x), px(y))
}

/// The edges around `corners`, in turn.
fn edges(corners: [Point<Pixels>; 4]) -> impl Iterator<Item = [Point<Pixels>; 2]> {
    (0..4).map(move |at| [corners[at], corners[(at + 1) % 4]])
}

/// Where `bitmap` shows on `picture`, and how to sample its image to draw
/// it there: its canvas fitted to the picture as it shows, turned and
/// cropped with it.
pub(crate) fn bitmap_place(
    bitmap: &Bitmap,
    picture: Bounds<Pixels>,
    framing: Option<&dyn Framing>,
) -> (Bounds<Pixels>, ContentTransform) {
    let (width, height) = framing.map_or(
        (
            f32::from(picture.size.width),
            f32::from(picture.size.height),
        ),
        |framing| framing.decoded(picture),
    );
    let rect = bitmap.rect_on(width / height);
    let ([x, y, width, height], content) = framing
        .map_or((rect, ContentTransform::IDENTITY), |framing| {
            framing.place(rect)
        });
    let rect = Bounds {
        origin: point(
            picture.origin.x + picture.size.width * x,
            picture.origin.y + picture.size.height * y,
        ),
        size: size(picture.size.width * width, picture.size.height * height),
    };
    (rect, content)
}

/// The bitmaps of `cues` and where each shows in `place`: where the stream
/// places it on the picture, those at the bottom risen to come down no
/// lower than text at the bottom does, as `style` has it (`risen`).
pub(crate) fn bitmaps_placed<'a>(
    cues: &'a Showing,
    style: &SubtitleStyle,
    place: &TextPlace,
) -> Vec<(&'a Bitmap, Bounds<Pixels>, ContentTransform)> {
    let bitmaps: Vec<&Bitmap> = cues.iter().flat_map(|cue| &cue.bitmaps).collect();
    if bitmaps.is_empty() {
        return Vec::new();
    }
    let placed: Vec<_> = (bitmaps.iter())
        .map(|bitmap| bitmap_place(bitmap, place.picture, place.framing))
        .collect();
    let style = style.clamped();
    let lowest = lowest(place, &style, font_size(place, &style));
    let rects = risen(
        placed.iter().map(|(rect, _)| *rect).collect(),
        place.visible,
        lowest,
    );
    (bitmaps.into_iter().zip(rects).zip(placed))
        .map(|((bitmap, rect), (_, content))| (bitmap, rect, content))
        .collect()
}

/// Bitmaps at `rects` (each one's left, top, width and height, as shares
/// of a picture) drawn into the picture alone, as casts draw them: those
/// at the bottom risen as they are on a block (`risen`), with no controls,
/// to where `style` has text at the bottom go.
pub fn risen_alone(rects: &[[f32; 4]], style: &SubtitleStyle) -> Vec<[f32; 4]> {
    let tall = TEXT_HEIGHT;
    let picture = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(tall), px(tall)),
    };
    let place = TextPlace {
        picture,
        framing: None,
        visible: picture,
        area: picture,
        controls_top: None,
        as_shapes: false,
    };
    let style = style.clamped();
    let lowest = lowest(&place, &style, font_size(&place, &style));
    let shown = (rects.iter())
        .map(|&[x, y, width, height]| Bounds {
            origin: point(px(x * tall), px(y * tall)),
            size: size(px(width * tall), px(height * tall)),
        })
        .collect();
    (risen(shown, picture, lowest).into_iter().zip(rects))
        .map(|(rect, &[x, _, width, height])| [x, f32::from(rect.top()) / tall, width, height])
        .collect()
}

/// Bitmaps showing at `rects`, those at the bottom risen: those whose
/// middle is below the middle of `visible`, the picture that shows, all
/// as far as the lowest of them must to come down no lower than `lowest`,
/// so they stay as they were to each other; the rest where they are.
pub(crate) fn risen(
    mut rects: Vec<Bounds<Pixels>>,
    visible: Bounds<Pixels>,
    lowest: f32,
) -> Vec<Bounds<Pixels>> {
    let middle = visible.center().y;
    let at_bottom = |rect: &Bounds<Pixels>| rect.center().y > middle;
    let rise = (rects.iter())
        .filter(|rect| at_bottom(rect))
        .map(|rect| lift(f32::from(rect.bottom()), lowest))
        .fold(0.0, f32::max);
    for rect in rects.iter_mut().filter(|rect| at_bottom(rect)) {
        rect.origin.y -= px(rise);
    }
    rects
}

/// Where bitmaps show: anywhere in the block, into the letterbox where a
/// canvas is wider than the picture; only on what's kept of a cropped
/// picture.
pub(crate) fn bitmap_bounds(
    picture: Bounds<Pixels>,
    bounds: Bounds<Pixels>,
    framing: Option<&dyn Framing>,
) -> Bounds<Pixels> {
    // The whole picture shows past what's kept of it.
    let [_, _, width, height] = framing.map_or([0.0, 0.0, 1.0, 1.0], |framing| {
        framing.place([0.0, 0.0, 1.0, 1.0]).0
    });
    if width.max(height) > 1.0 + 1e-4 {
        picture
    } else {
        bounds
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
) -> impl Iterator<Item = Bounds<Pixels>> {
    if !inverse {
        return [Some(inner), None, None, None].into_iter().flatten();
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
    .map(|(from, to)| {
        Some(Bounds::from_corners(from, to))
            .filter(|band| band.size.width > px(0.) && band.size.height > px(0.))
    })
    .into_iter()
    .flatten()
}

#[cfg(test)]
#[path = "tests/paint.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/paint_properties.rs"]
mod properties;

#[cfg(test)]
#[path = "tests/paint_hardware.rs"]
mod hardware;
