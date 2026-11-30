use std::rc::Rc;

use gpui::TestAppContext;

use super::*;
use crate::ass::{self, Dialogue, Script};
use crate::cue::CueContent;
use crate::render::testing::{Turned, Upright};
use crate::text::parse_plain;

#[cfg(target_os = "macos")]
#[path = "paint+macos.rs"]
mod macos;

fn bounds(left: f32, top: f32, right: f32, bottom: f32) -> Bounds<Pixels> {
    Bounds::from_corners(point(px(left), px(top)), point(px(right), px(bottom)))
}

#[test]
fn what_is_clipped_shows_within_a_rectangle_or_around_it_in_bands() {
    let window = bounds(0.0, 0.0, 100.0, 50.0);
    let inner = bounds(10.0, 20.0, 30.0, 40.0);
    assert_eq!(masks(inner, false, window).collect::<Vec<_>>(), [inner]);
    let around = |inner| masks(inner, true, window).collect::<Vec<_>>();
    assert_eq!(
        around(inner),
        [
            bounds(0.0, 0.0, 100.0, 20.0),
            bounds(0.0, 40.0, 100.0, 50.0),
            bounds(0.0, 20.0, 10.0, 40.0),
            bounds(30.0, 20.0, 100.0, 40.0),
        ]
    );
    // Only what's within: past the edges, none above, below or left.
    assert_eq!(
        around(bounds(-5.0, -5.0, 30.0, 60.0)),
        [bounds(30.0, 0.0, 100.0, 50.0)]
    );
    // Nothing in it, or all outside: everything, in bands.
    for empty in [
        bounds(10.0, 20.0, 10.0, 20.0),
        bounds(200.0, 10.0, 300.0, 20.0),
    ] {
        let bands = around(empty);
        let area: f32 = bands
            .iter()
            .map(|band| f32::from(band.size.width) * f32::from(band.size.height))
            .sum();
        assert_eq!(area, 100.0 * 50.0, "{empty:?}");
        assert!(
            bands
                .iter()
                .all(|band| band.intersect(&empty).size.width <= px(0.)
                    || band.intersect(&empty).size.height <= px(0.))
        );
    }
    // All of it covered: nothing.
    assert_eq!(around(bounds(-1.0, -1.0, 101.0, 51.0)), []);
}

/// A picture of which the part `kept`, across and down, shows, upright.
struct Cropped((f32, f32));

impl Framing for Cropped {
    fn fit(&self, bounds: Bounds<Pixels>, _: bool) -> Bounds<Pixels> {
        bounds
    }

    fn decoded(&self, shown: Bounds<Pixels>) -> (f32, f32) {
        let (across, down) = self.0;
        (
            f32::from(shown.size.width) / across,
            f32::from(shown.size.height) / down,
        )
    }

    fn place(&self, rect: [f32; 4]) -> ([f32; 4], ContentTransform) {
        let (across, down) = self.0;
        let [x, y, width, height] = rect;
        let kept = |at: f32, part: f32| (at - 0.5) / part + 0.5;
        (
            [
                kept(x, across),
                kept(y, down),
                width / across,
                height / down,
            ],
            ContentTransform::IDENTITY,
        )
    }
}

fn bitmap(rect: [f32; 4], fitted: Option<f32>) -> Bitmap {
    Bitmap {
        image: crate::bitmap::Image::from_bgra(1, 1, vec![255; 4]).unwrap(),
        rect,
        fitted,
    }
}

#[track_caller]
fn near_bounds(seen: Bounds<Pixels>, expected: Bounds<Pixels>) {
    let sides = |b: Bounds<Pixels>| [b.left(), b.top(), b.right(), b.bottom()].map(f32::from);
    assert!(
        sides(seen)
            .iter()
            .zip(sides(expected))
            .all(|(seen, expected)| (seen - expected).abs() < 0.01),
        "{seen:?}, not {expected:?}"
    );
}

#[test]
fn a_pgs_canvas_fits_the_pictures_height_and_others_stretch_over_it() {
    // 1920×800 shown at 960×400; a line low across the middle half of
    // its canvas.
    let picture = bounds(0.0, 0.0, 960.0, 400.0);
    let line = [0.25, 0.8, 0.5, 0.1];
    let (stretched, _) = bitmap_place(&bitmap(line, None), picture, None);
    near_bounds(stretched, bounds(240.0, 320.0, 720.0, 360.0));
    // A 16:9 canvas is 400 px tall, so 711 across, from 124.
    let fitted = bitmap(line, Some(16.0 / 9.0));
    let (rect, _) = bitmap_place(&fitted, picture, None);
    near_bounds(rect, bounds(302.222, 320.0, 657.778, 360.0));
    let upright = &Turned {
        size: (1920.0, 800.0),
        turned: false,
    };
    let (rect, _) = bitmap_place(&fitted, picture, Some(upright));
    near_bounds(rect, bounds(302.222, 320.0, 657.778, 360.0));
    // Fitted to the picture as decoded, then turned with it: its bottom
    // is the shown picture's left.
    let turned = &Turned {
        size: (1920.0, 800.0),
        turned: true,
    };
    let (rect, sampling) = bitmap_place(&fitted, bounds(0.0, 0.0, 400.0, 960.0), Some(turned));
    near_bounds(rect, bounds(40.0, 302.222, 80.0, 657.778));
    assert_eq!(sampling.origin, [0.0, 1.0]);
    // Half of it kept across: fitted to the whole, the part kept shows.
    let (rect, _) = bitmap_place(
        &fitted,
        bounds(0.0, 0.0, 480.0, 400.0),
        Some(&Cropped((0.5, 1.0))),
    );
    near_bounds(rect, bounds(62.222, 320.0, 417.778, 360.0));
}

#[test]
fn bitmaps_show_in_the_letterbox_but_not_where_the_picture_is_cropped() {
    let block = bounds(0.0, 0.0, 640.0, 360.0);
    let picture = bounds(80.0, 0.0, 560.0, 360.0);
    assert_eq!(bitmap_bounds(picture, block, None), block);
    let upright = &Turned {
        size: (480.0, 360.0),
        turned: false,
    };
    let turned = &Turned {
        size: (360.0, 480.0),
        turned: true,
    };
    for framing in [upright as &dyn Framing, turned, &Cropped((1.0, 1.0))] {
        assert_eq!(bitmap_bounds(picture, block, Some(framing)), block);
    }
    for kept in [(0.5, 1.0), (1.0, 0.75), (0.999, 1.0)] {
        assert_eq!(
            bitmap_bounds(picture, block, Some(&Cropped(kept))),
            picture,
            "{kept:?}"
        );
    }
}

fn cues(words: &str) -> Showing {
    let cue = CueContent {
        texts: parse_plain(words).into_iter().collect(),
        bitmaps: Vec::new(),
    };
    Arc::new([Arc::new(cue)])
}

/// A 640 × 360 block, all picture, as `framing` shows it.
fn place(framing: &dyn Framing) -> TextPlace<'_> {
    let block = bounds(0.0, 0.0, 640.0, 360.0);
    TextPlace {
        picture: block,
        framing: Some(framing),
        visible: block,
        area: block,
        controls_top: None,
        as_shapes: false,
    }
}

fn layout(style: SubtitleStyle, font: &str) -> Layout {
    Layout {
        framing: None,
        cover: false,
        controls_height: px(0.),
        controls_pinned: false,
        mouse_in_window: false,
        font: SharedString::from(font.to_owned()),
        style,
    }
}

#[test]
fn text_is_laid_out_again_only_when_what_its_for_changes() {
    let mut cx = TestAppContext::with_native_text();
    let words = cues("Hi");
    let upright = &Turned {
        size: (640.0, 360.0),
        turned: false,
    };
    let base = layout(SubtitleStyle::default(), "Helvetica");
    cx.add_empty_window().update(|window, _| {
        let laid = Laid::new(&words, &base, &place(upright), Places::default(), window);
        assert!(!laid.marks.is_empty());
        assert!(laid.fits(&words, &base, &place(upright)));
        // The same cues, gathered again.
        let again: Showing = words.iter().cloned().collect();
        assert!(laid.fits(&again, &base, &place(upright)));
        // Others, even of the same words, or none.
        assert!(!laid.fits(&cues("Hi"), &base, &place(upright)));
        assert!(!laid.fits(&Showing::default(), &base, &place(upright)));
        // Another style or font.
        let bigger = SubtitleStyle {
            size: 2.0,
            ..SubtitleStyle::default()
        };
        assert!(!laid.fits(&words, &layout(bigger, "Helvetica"), &place(upright)));
        assert!(!laid.fits(
            &words,
            &layout(SubtitleStyle::default(), "Georgia"),
            &place(upright)
        ));
        // The picture, the part of it in the block, where the text goes or
        // the controls' top somewhere else.
        let half = bounds(0.0, 0.0, 320.0, 180.0);
        let elsewhere = [
            TextPlace {
                picture: half,
                ..place(upright)
            },
            TextPlace {
                visible: half,
                ..place(upright)
            },
            TextPlace {
                area: half,
                ..place(upright)
            },
            TextPlace {
                controls_top: Some(px(300.)),
                ..place(upright)
            },
        ];
        for place in &elsewhere {
            assert!(!laid.fits(&words, &base, place));
        }
        // The picture turned, or cropped, or not known.
        let turned = &Turned {
            turned: true,
            ..*upright
        };
        assert!(!laid.fits(&words, &base, &place(turned)));
        let (cropped, whole) = (&Cropped((0.5, 1.0)), &Cropped((1.0, 1.0)));
        let laid = Laid::new(&words, &base, &place(whole), Places::default(), window);
        assert!(laid.fits(&words, &base, &place(whole)));
        assert!(!laid.fits(&words, &base, &place(cropped)));
        let unknown = TextPlace {
            framing: None,
            ..place(whole)
        };
        assert!(!laid.fits(&words, &base, &unknown));
        // Or of other pixels.
        let (hd, sd) = (
            &Upright(Some((1920.0, 1080.0)), None),
            &Upright(Some((720.0, 480.0)), None),
        );
        let sized = Laid::new(&words, &base, &place(hd), Places::default(), window);
        assert!(sized.fits(&words, &base, &place(hd)));
        assert!(!sized.fits(&words, &base, &place(sd)));
        // Kept while it fits, else laid out again.
        let marks = laid.marks.as_ptr();
        let laid = Laid::kept(Some(laid), &words, &base, &place(whole), window);
        assert_eq!(laid.marks.as_ptr(), marks);
        let others = cues("Hello there");
        let laid = Laid::kept(Some(laid), &others, &base, &place(whole), window);
        assert!(Arc::ptr_eq(&laid.cues, &others));
        let fresh = Laid::kept(None, &words, &base, &place(whole), window);
        assert!(Arc::ptr_eq(&fresh.cues, &words));
    });
    cx.quit();
}

/// Lines of a script 640 × 360 in Helvetica 36 tall, with no outlines or
/// shadows, each a ReadOrder and a text, a cue each.
fn events(lines: &[(i32, &str)]) -> Showing {
    let script = Script::parse(
        "[Script Info]\nPlayResX: 640\nPlayResY: 360\n\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, Outline, Shadow\n\
         Style: Default,Helvetica,36,0,0\n",
    );
    lines
        .iter()
        .map(|(order, text)| {
            let source = format!("{order},0,Default,,0,0,0,,{text}");
            let line = Dialogue::parse(&source);
            Arc::new(CueContent {
                texts: ass::parse(line.text, Some((&script, &line)))
                    .into_iter()
                    .collect(),
                bitmaps: Vec::new(),
            })
        })
        .collect()
}

/// The top of each line laid out.
fn tops(laid: &Laid) -> Vec<f32> {
    laid.marks
        .iter()
        .filter_map(|mark| match mark {
            TextMark::Line { area, .. } => Some(f32::from(area.top())),
            _ => None,
        })
        .collect()
}

#[test]
fn lines_keep_their_places_while_only_what_shows_changes() {
    let mut cx = TestAppContext::with_native_text();
    let whole = &Cropped((1.0, 1.0));
    let base = layout(SubtitleStyle::default(), "Helvetica");
    cx.add_empty_window().update(|window, _| {
        let both = events(&[(1, "One"), (2, "Two")]);
        let laid = Laid::new(&both, &base, &place(whole), Places::default(), window);
        let [one, two] = tops(&laid)[..] else {
            panic!("{:?}", tops(&laid));
        };
        assert!(two < one);
        // The first gone, the second stays.
        let second = events(&[(2, "Two")]);
        let laid = Laid::kept(Some(laid), &second, &base, &place(whole), window);
        assert_eq!(tops(&laid), [two]);
        // Laid out for another font, it's where it would be alone.
        let other = layout(SubtitleStyle::default(), "Georgia");
        let laid = Laid::kept(Some(laid), &second, &other, &place(whole), window);
        assert_eq!(tops(&laid), [one]);
        // The first back, the second stays where it is now.
        let laid = Laid::kept(Some(laid), &both, &other, &place(whole), window);
        assert_eq!(tops(&laid), [two, one]);
        // Or anywhere else.
        let elsewhere = TextPlace {
            visible: bounds(0.0, 0.0, 640.0, 359.0),
            ..place(whole)
        };
        let laid = Laid::kept(Some(laid), &second, &other, &elsewhere, window);
        assert_eq!(tops(&laid), [one - 1.0]);
    });
    cx.quit();
}

/// `cues` over a window, as a block shows them, and how many times
/// they've been rendered.
struct Overlaid {
    cues: Showing,
    renders: usize,
}

impl Overlaid {
    fn new(cues: Showing) -> Self {
        Self { cues, renders: 0 }
    }
}

impl Render for Overlaid {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        self.renders += 1;
        let layout = layout(SubtitleStyle::default(), "Helvetica");
        gpui::div()
            .size_full()
            .child(overlay(self.cues.clone(), layout))
    }
}

/// `Overlaid` cues in a view that's cached, drawn again as they were
/// while only what's around them changes; how many times that's been
/// rendered; and whether a box clipped to `CORNER` is drawn before them.
struct Cached(gpui::Entity<Overlaid>, usize, bool);

/// A triangle in a window's top left corner.
const CORNER: [[f32; 2]; 3] = [[0.0, 0.0], [8.0, 0.0], [0.0, 8.0]];

impl Render for Cached {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        self.1 += 1;
        let style = gpui::StyleRefinement::default().size_full();
        let corner = self.2.then(|| {
            let paint = |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut gpui::App| {
                let edges = closed(&CORNER)
                    .into_iter()
                    .map(|edge| edge.map(|[x, y]| point(px(x), px(y))));
                window.with_clip_shape(edges, false, |window| {
                    window.paint_quad(gpui::fill(bounds, gpui::black()));
                });
            };
            gpui::canvas(|_, _, _| (), paint).absolute().size(px(8.))
        });
        gpui::div()
            .size_full()
            .children(corner)
            .child(gpui::AnyView::from(self.0.clone()).cached(style))
    }
}

#[test]
fn a_vector_clip_paints_its_line_clipped_to_its_drawing() {
    let mut cx = TestAppContext::with_native_text();
    let lines = events(&[
        (0, r"{\clip(m 0 0 l 320 0 320 360 0 360)}Hi"),
        (1, r"{\iclip(m 0 0 l 640 0 0 360)}There"),
        (2, "Plain"),
    ]);
    let (_, window) = cx.add_window_view(|_, _| Overlaid::new(lines));
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    let (viewport, shapes) =
        window.update(|window, _| (window.viewport_size(), window.painted_clip_shapes()));
    cx.quit();
    // On the picture, which fills the window; level edges left out.
    let (across, down) = (
        f32::from(viewport.width) / 640.0,
        f32::from(viewport.height) / 360.0,
    );
    let at = |x: f32, y: f32| point(px(x * across), px(y * down));
    assert_eq!(shapes.len(), 2, "{shapes:?}");
    let (edges, inverse, clipped, within) = &shapes[0];
    assert_eq!(
        *edges,
        [
            [at(320.0, 0.0), at(320.0, 360.0)],
            [at(0.0, 360.0), at(0.0, 0.0)]
        ]
    );
    assert!(!inverse);
    assert_eq!(*clipped, 2, "its letters clipped, no more");
    assert_eq!(*within, None);
    let (edges, inverse, clipped, within) = &shapes[1];
    assert_eq!(
        *edges,
        [
            [at(640.0, 0.0), at(0.0, 360.0)],
            [at(0.0, 360.0), at(0.0, 0.0)]
        ]
    );
    assert!(*inverse);
    assert_eq!(*clipped, 5, "its letters clipped, no more");
    assert_eq!(*within, None);
}

#[test]
fn a_vector_clip_is_drawn_again_with_what_it_clips() {
    let mut cx = TestAppContext::with_native_text();
    let lines = events(&[(
        0,
        r"{\clip(m 0 0 l 320 0 320 360 0 360)}Hi{\p1}m 0 0 l 10 0 10 10",
    )]);
    let (around, window) =
        cx.add_window_view(|_, cx| Cached(cx.new(|_| Overlaid::new(lines)), 0, false));
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    let renders = |window: &mut gpui::VisualTestContext| {
        window.update(|_, cx| {
            let cached = around.read(cx);
            (cached.1, cached.0.read(cx).renders)
        })
    };
    let (around_before, cues_before) = renders(window);
    let drawn = window.update(|window, _| window.painted_clip_shapes());
    // What's around the cues changes, a shape drawn before them; they're
    // drawn as they were, clipped to theirs, numbered after it, the
    // drawing's within the clip's still.
    window.update(|_, cx| {
        around.update(cx, |around, cx| {
            around.2 = true;
            cx.notify();
        });
    });
    window.run_until_parked();
    let (around_after, cues_after) = renders(window);
    let replayed = window.update(|window, _| window.painted_clip_shapes());
    cx.quit();
    assert_eq!(around_after, around_before + 1, "drawn again");
    assert_eq!(cues_after, cues_before, "the cues as they were");
    assert_eq!(drawn.len(), 2);
    assert_eq!(drawn[1].3, Some(0));
    let at = |[x, y]: [f32; 2]| point(px(x), px(y));
    let corner = (
        vec![
            [at(CORNER[1]), at(CORNER[2])],
            [at(CORNER[2]), at(CORNER[0])],
        ],
        false,
        1,
        None,
    );
    let (edges, inverse, clipped, _) = drawn[1].clone();
    let within = (edges, inverse, clipped, Some(1));
    assert_eq!(replayed, [corner, drawn[0].clone(), within]);
}

#[test]
fn a_drawing_paints_as_a_shape_within_its_lines_vector_clip() {
    let mut cx = TestAppContext::with_native_text();
    let lines = events(&[
        (0, r"{\an7\pos(0,0)\p1}m 0 0 l 100 0 100 50 0 50"),
        (
            1,
            r"{\an7\pos(0,100)\clip(m 0 0 l 320 0 320 360 0 360)\p1}m 0 0 l 100 0 100 50 0 50",
        ),
    ]);
    let (_, window) = cx.add_window_view(|_, _| Overlaid::new(lines));
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    let (viewport, shapes) =
        window.update(|window, _| (window.viewport_size(), window.painted_clip_shapes()));
    cx.quit();
    let (across, down) = (
        f32::from(viewport.width) / 640.0,
        f32::from(viewport.height) / 360.0,
    );
    let at = |x: f32, y: f32| point(px(x * across), px(y * down));
    let sides = |top: f32| {
        vec![
            [at(100.0, top), at(100.0, top + 50.0)],
            [at(0.0, top + 50.0), at(0.0, top)],
        ]
    };
    // Its fill clipped to it, and within the line's clip, which clips no
    // more.
    assert_eq!(shapes.len(), 3, "{shapes:?}");
    assert_eq!(shapes[0], (sides(0.0), false, 1, None));
    assert_eq!((shapes[1].2, shapes[1].3), (0, None));
    assert_eq!(shapes[2], (sides(100.0), false, 1, Some(1)));
}

/// The edges of a contour through `points`, closed.
fn closed(points: &[[f32; 2]]) -> Vec<crate::ass::Edge> {
    let next = points.iter().cycle().skip(1);
    points
        .iter()
        .zip(next)
        .map(|(from, to)| [*from, *to])
        .collect()
}

/// What a window showing `lines` drew: the script's units across and down
/// in its pixels, its projections, sprites, quads and clip shapes.
type Painted = (
    (f32, f32),
    Vec<([[f32; 3]; 3], f32)>,
    Vec<(Bounds<Pixels>, Option<usize>)>,
    Vec<(Bounds<Pixels>, gpui::Background)>,
    Vec<(Vec<[Point<Pixels>; 2]>, bool, usize, Option<usize>)>,
);

fn painted_turned(lines: &[(i32, &str)]) -> Painted {
    let mut cx = TestAppContext::with_native_text();
    let lines = events(lines);
    let (_, window) = cx.add_window_view(|_, _| Overlaid::new(lines));
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    let painted = window.update(|window, _| {
        let viewport = window.viewport_size();
        (
            (
                f32::from(viewport.width) / 640.0,
                f32::from(viewport.height) / 360.0,
            ),
            window.painted_projections(),
            window.painted_sprites(),
            window.painted_quads(),
            window.painted_clip_shapes(),
        )
    });
    cx.quit();
    painted
}

/// Where `point` shows through a projection as `painted_projections`
/// gives it.
fn shown_through((matrix, floor): ([[f32; 3]; 3], f32), point: [f32; 2]) -> [f32; 2] {
    let projection = Projection {
        matrix,
        floor,
        stretch: 1.0,
    };
    projection.apply(point)
}

fn assert_near([x, y]: [f32; 2], [ex, ey]: [f32; 2]) {
    assert!(
        (x - ex).abs() < 0.01 && (y - ey).abs() < 0.01,
        "{x}, {y} not {ex}, {ey}"
    );
}

#[test]
fn a_turned_line_paints_its_letters_through_its_projection() {
    let ((across, down), projections, sprites, _, _) = painted_turned(&[
        (0, r"{\an7\pos(100,100)\org(100,100)\frz90}H"),
        (1, r"{\an7\pos(100,200)\fscx200}H"),
        (2, r"{\an7\pos(100,300)}H"),
    ]);
    // The letter turned a quarter about its `\org`, and the stretched one
    // drawn through one as it is.
    assert_eq!(projections.len(), 2, "{projections:?}");
    let (pivot_x, pivot_y) = (100.0 * across, 100.0 * down);
    assert_near(
        shown_through(projections[0], [pivot_x + 10.0, pivot_y]),
        [pivot_x, pivot_y - 10.0],
    );
    assert_eq!(
        projections[1].0,
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
    );
    let through: Vec<Option<usize>> = sprites.iter().map(|(_, through)| *through).collect();
    assert_eq!(through, [Some(0), Some(1), None]);
    // Stretched twice as wide about its origin.
    let (wide, plain) = (sprites[1].0, sprites[2].0);
    let origin = 100.0 * across;
    assert_near(
        [f32::from(wide.left()) - origin, f32::from(wide.size.width)],
        [
            (f32::from(plain.left()) - origin) * 2.0,
            f32::from(plain.size.width) * 2.0,
        ],
    );
}

#[test]
fn a_turned_drawing_is_filled_within_its_edges_mapped_through_its_projection() {
    let ((across, down), projections, _, quads, shapes) = painted_turned(&[(
        0,
        r"{\an7\pos(400,100)\org(400,100)\frz90\p1}m 0 0 l 100 0 100 50 0 50",
    )]);
    // Its row's and its drawing's.
    assert_eq!(projections.len(), 2, "{projections:?}");
    assert_eq!(projections[0], projections[1]);
    let at = |x: f32, y: f32| shown_through(projections[1], [x * across, y * down]);
    // Its fill a quad around where it shows, clipped to its edges mapped
    // through its projection, within the drawing's.
    let (shown_left, shown_top) = (at(400.0, 100.0), at(500.0, 150.0));
    let [(fill, _)] = quads[..] else {
        panic!("{quads:?}");
    };
    assert_near(
        [f32::from(fill.left()), f32::from(fill.top())],
        [
            shown_left[0].min(shown_top[0]),
            shown_left[1].min(shown_top[1]),
        ],
    );
    assert_near(
        [f32::from(fill.right()), f32::from(fill.bottom())],
        [
            shown_left[0].max(shown_top[0]),
            shown_left[1].max(shown_top[1]),
        ],
    );
    assert_eq!(shapes.len(), 2, "{shapes:?}");
    let (drawing, _, _, _) = &shapes[0];
    let (box_edges, inverse, clipped, within) = &shapes[1];
    assert!(!inverse);
    assert_eq!((*clipped, *within), (1, Some(0)));
    let mapped = |edges: &[[Point<Pixels>; 2]]| -> Vec<[f32; 2]> {
        let mut ends: Vec<[f32; 2]> = edges
            .iter()
            .flatten()
            .map(|point| [f32::from(point.x), f32::from(point.y)])
            .collect();
        ends.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
        ends.dedup_by(|a, b| (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01);
        ends
    };
    let corners = mapped(drawing);
    assert_eq!(corners, mapped(box_edges));
    assert_eq!(corners.len(), 4, "{corners:?}");
    for corner in [
        at(400.0, 100.0),
        at(500.0, 100.0),
        at(500.0, 150.0),
        at(400.0, 150.0),
    ] {
        assert!(
            corners
                .iter()
                .any(|[x, y]| (x - corner[0]).abs() < 0.01 && (y - corner[1]).abs() < 0.01),
            "{corner:?} in {corners:?}"
        );
    }
}

/// `marks` painted as they are over the whole window.
struct Marked(Rc<Vec<TextMark>>);

impl Render for Marked {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let marks = Rc::clone(&self.0);
        gpui::canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                for mark in marks.iter() {
                    paint_mark(mark, bounds, None, window);
                }
            },
        )
        .size_full()
    }
}

#[test]
fn marks_within_two_projections_are_drawn_through_both() {
    let mut cx = TestAppContext::with_native_text();
    let moved = Projection {
        matrix: [[1.0, 0.0, 10.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        ..Projection::IDENTITY
    };
    // A quarter turn about (50, 50).
    let turned = Projection {
        matrix: [[0.0, 1.0, 0.0], [-1.0, 0.0, 100.0], [0.0, 0.0, 1.0]],
        ..Projection::IDENTITY
    };
    let bounds = Bounds {
        origin: point(px(40.0), px(40.0)),
        size: size(px(20.0), px(10.0)),
    };
    let filled = || TextMark::Background {
        bounds,
        radius: px(0.0),
        color: gpui::black(),
    };
    let marks = vec![TextMark::Transformed {
        projection: moved,
        marks: vec![TextMark::Transformed {
            projection: turned,
            marks: vec![
                filled(),
                TextMark::Clipped {
                    bounds,
                    inverse: true,
                    marks: vec![filled()],
                },
            ],
        }],
    }];
    let (_, window) = cx.add_window_view(|_, _| Marked(Rc::new(marks)));
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    let (projections, shapes) =
        window.update(|window, _| (window.painted_projections(), window.painted_clip_shapes()));
    cx.quit();
    // Glyphs within would be drawn through the two, one after the other.
    let both = moved.after(&turned);
    let matrices: Vec<[[f32; 3]; 3]> = projections.iter().map(|(matrix, _)| *matrix).collect();
    assert_eq!(matrices, [moved.matrix, both.matrix]);
    // The box mapped through both, and clipped outside where the rectangle
    // shows through both: the ends of their edges, level ones left out.
    let corners = |edges: &[[Point<Pixels>; 2]]| -> Vec<[f32; 2]> {
        let mut ends: Vec<[f32; 2]> = edges
            .iter()
            .flatten()
            .map(|at| [f32::from(at.x), f32::from(at.y)])
            .collect();
        ends.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
        ends.dedup();
        ends
    };
    let mut expected: Vec<[f32; 2]> = [[40.0, 40.0], [60.0, 40.0], [60.0, 50.0], [40.0, 50.0]]
        .into_iter()
        .map(|at| both.apply(at))
        .collect();
    expected.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    let inverses: Vec<bool> = shapes.iter().map(|(_, inverse, _, _)| *inverse).collect();
    assert_eq!(inverses, [false, true, false], "{shapes:?}");
    for (edges, ..) in &shapes {
        assert_eq!(corners(edges), expected);
    }
}

/// What a window showing `lines` drew: the script's units across and down
/// in its pixels, its scale factor, its blurs and its sprites.
type Blurred = (
    (f32, f32),
    f32,
    Vec<(Bounds<Pixels>, gpui::Blur, usize)>,
    Vec<(Bounds<Pixels>, Option<usize>)>,
);

fn painted_blurred(lines: &[(i32, &str)]) -> Blurred {
    let mut cx = TestAppContext::with_native_text();
    let lines = events(lines);
    let (_, window) = cx.add_window_view(|_, _| Overlaid::new(lines));
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    let painted = window.update(|window, _| {
        let viewport = window.viewport_size();
        (
            (
                f32::from(viewport.width) / 640.0,
                f32::from(viewport.height) / 360.0,
            ),
            window.scale_factor(),
            window.painted_blurs(),
            window.painted_sprites(),
        )
    });
    cx.quit();
    painted
}

#[test]
fn a_blurred_line_paints_its_letters_in_a_blur_as_far_as_it_reaches() {
    let ((across, down), scale, blurs, sprites) = painted_blurred(&[
        (0, r"{\an7\pos(100,100)\blur2}H"),
        (1, r"{\an7\pos(100,200)\be1}H"),
        (2, r"{\an7\pos(100,300)}H"),
    ]);
    // A Gaussian as wide as libass blurs `\blur2` at the script's scale,
    // and a pass of `\be1`; the unblurred letter in neither.
    let kinds: Vec<([f32; 2], u8)> = blurs
        .iter()
        .map(|(_, blur, _)| (blur.sigma, blur.passes))
        .collect();
    assert_eq!(kinds.len(), 2, "{kinds:?}");
    let sigma = [across, down].map(|scale| 2.0 * scale * 0.849_321_8);
    assert_near(kinds[0].0, sigma);
    assert_eq!(kinds[0].1, 0);
    assert_eq!(kinds[1], ([0.0; 2], 1));
    let drawn: Vec<usize> = blurs.iter().map(|(_, _, drawn)| *drawn).collect();
    assert_eq!(drawn, [1, 1]);
    assert_eq!(sprites.len(), 3, "{sprites:?}");
    // Where each is drawn, grown by as many pixels as its blur reaches.
    let reaches = [sigma.map(|sigma| (3.0 * sigma * scale).ceil()), [1.0; 2]];
    for (((bounds, ..), (letter, _)), [x, y]) in blurs.iter().zip(&sprites).zip(reaches) {
        let [x, y] = [x / scale, y / scale];
        assert_near(
            [f32::from(bounds.left()), f32::from(bounds.top())],
            [f32::from(letter.left()) - x, f32::from(letter.top()) - y],
        );
        assert_near(
            [f32::from(bounds.right()), f32::from(bounds.bottom())],
            [
                f32::from(letter.right()) + x,
                f32::from(letter.bottom()) + y,
            ],
        );
    }
}

/// What a window showing `lines` drew: the script's units across and down
/// in its pixels, its scale factor, its shapes and its sprites.
type Shapes = (
    (f32, f32),
    f32,
    Vec<(Bounds<Pixels>, [Pixels; 2], gpui::Blur, usize, usize)>,
    Vec<(Bounds<Pixels>, Option<usize>)>,
);

fn painted_shapes(lines: &[(i32, &str)]) -> Shapes {
    shapes_of(events(lines))
}

/// What a window showing `cues` drew, as `painted_shapes` says.
fn shapes_of(cues: Showing) -> Shapes {
    let mut cx = TestAppContext::with_native_text();
    let (_, window) = cx.add_window_view(|_, _| Overlaid::new(cues));
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    let painted = window.update(|window, _| {
        let viewport = window.viewport_size();
        (
            (
                f32::from(viewport.width) / 640.0,
                f32::from(viewport.height) / 360.0,
            ),
            window.scale_factor(),
            window.painted_shapes(),
            window.painted_sprites(),
        )
    });
    cx.quit();
    painted
}

#[cfg(not(target_os = "windows"))]
#[test]
fn the_settings_outline_is_painted_as_one_shape_of_its_rows() {
    use crate::render::theme::{EDGE_WIDTH, FONT_SIZE, MAX_FONT_SIZE, MIN_FONT_SIZE};
    let ((_, down), _, shapes, sprites) = shapes_of(cues("HH\nHH"));
    let font = (down * 360.0 * FONT_SIZE).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
    let kinds: Vec<([f32; 2], u8, usize, usize)> = shapes
        .iter()
        .map(|(_, grown, blur, drawn, cut)| (grown.map(f32::from), blur.passes, *drawn, *cut))
        .collect();
    assert_eq!(kinds, [([(font * EDGE_WIDTH).max(1.0); 2], 0, 4, 0)]);
    // Its letters, then the text's over it, each where its edge is.
    assert_eq!(sprites.len(), 8, "{sprites:?}");
    let at = |sprites: &[(Bounds<Pixels>, Option<usize>)]| -> Vec<_> {
        sprites.iter().map(|(bounds, _)| bounds.origin).collect()
    };
    assert_eq!(at(&sprites[..4]), at(&sprites[4..]));
}

#[cfg(not(target_os = "windows"))]
#[test]
fn an_outlined_lines_outline_and_shadow_are_each_painted_as_one_shape() {
    let ((across, down), scale, shapes, sprites) = painted_shapes(&[
        (0, r"{\an7\pos(100,100)\bord3\shad2}HH"),
        (1, r"{\an7\pos(100,200)\bord2\1a&H80&}H"),
        (2, r"{\an7\pos(100,300)\bord2\blur1}H"),
        (3, r"{\an7\pos(300,300)}H"),
    ]);
    // Its shadow and outline of its letters, grown as wide as its outline;
    // cut out by a see-through fill; blurred with it; none for a letter
    // with neither.
    let kinds: Vec<([f32; 2], u8, usize, usize)> = shapes
        .iter()
        .map(|(_, grown, blur, drawn, cut)| (grown.map(f32::from), blur.passes, *drawn, *cut))
        .collect();
    let grown = |width: f32| [width * across, width * down];
    assert_eq!(
        kinds,
        [
            (grown(3.0), 0, 2, 0),
            (grown(3.0), 0, 2, 0),
            (grown(2.0), 0, 1, 1),
            (grown(2.0), 0, 1, 0),
        ]
    );
    let sigma = [across, down].map(|scale| scale * 0.849_321_8);
    for (_, _, blur, ..) in &shapes[..3] {
        assert_eq!(blur.sigma, [0.0; 2]);
    }
    assert_near(shapes[3].2.sigma, sigma);
    // Where each is drawn, from its first letter by as far as it's grown
    // and blurred.
    assert_eq!(sprites.len(), 12, "{sprites:?}");
    let letter = |at: usize| {
        let (bounds, _) = sprites[at];
        [f32::from(bounds.left()), f32::from(bounds.top())]
    };
    let blurred = sigma.map(|sigma| (3.0 * sigma * scale).ceil() / scale);
    let reaches = [
        (letter(0), grown(3.0)),
        (letter(2), grown(3.0)),
        (letter(7), grown(2.0)),
        (
            letter(10),
            [grown(2.0)[0] + blurred[0], grown(2.0)[1] + blurred[1]],
        ),
    ];
    for ((bounds, ..), ([x, y], [across, down])) in shapes.iter().zip(reaches) {
        assert_near(
            [f32::from(bounds.left()), f32::from(bounds.top())],
            [x - across, y - down],
        );
    }
}

/// What a window showing `cues` as the player does paints, and what
/// `paint_cues` paints for them with no window, as big and at its scale.
fn painted_both_ways(cues: Showing) -> (String, String) {
    let mut cx = TestAppContext::with_native_text();
    let (_, window) = cx.add_window_view(|_, _| Overlaid::new(cues.clone()));
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    let painted = window.update(|window, _| {
        let mut painter = window.scene_painter();
        let style = SubtitleStyle::default();
        let font = SharedString::from("Helvetica");
        let places = &mut Places::default();
        paint_cues(
            &cues,
            &style,
            &font,
            None,
            places,
            window.text_system(),
            &mut painter,
        );
        (window.painted_scene(), painter.painted())
    });
    cx.quit();
    painted
}

#[test]
fn subtitles_painted_with_no_window_are_what_a_window_paints() {
    let lines: [&[(i32, &str)]; 5] = [
        &[(0, "Plain words, two rows of them\\Nhere")],
        &[(0, r"{\bord3\shad2\3c&H0000FF&}Outlined, shadowed")],
        &[(0, r"{\blur3}Blurred"), (1, r"{\an8\be2}Edges")],
        &[(0, r"{\frx20\fry30\frz10}Turned")],
        &[(
            0,
            r"{\clip(m 0 200 l 640 360 0 360)\bord2}Clipped to a drawing",
        )],
    ];
    for lines in lines {
        let (window, painter) = painted_both_ways(events(lines));
        assert!(window.contains("MonochromeSprite"), "{lines:?}: {window}");
        assert_eq!(window, painter, "{lines:?}");
    }
    // A PGS line low on its 16:9 canvas, under a line of text.
    let image = crate::bitmap::Image::from_bgra(2, 2, [[255, 0, 0, 255]; 4].concat()).unwrap();
    let pgs = CueContent {
        texts: Vec::new(),
        bitmaps: vec![Bitmap {
            image,
            rect: [0.25, 0.8, 0.5, 0.1],
            fitted: Some(16.0 / 9.0),
        }],
    };
    let mut both = events(&[(0, "Over a bitmap")]).to_vec();
    both.push(Arc::new(pgs));
    let (window, painter) = painted_both_ways(both.into());
    assert!(window.contains("PolychromeSprite"), "{window}");
    assert_eq!(window, painter);
}

/// `cues` drawn over a picture `width` × `height` by gpui's renderer with
/// no window, each pixel premultiplied sRGB and alpha, and by the
/// rasterizer over mid grey, each pixel's sRGB.
#[cfg(not(target_os = "windows"))]
fn drawn_both_ways(cues: &Showing, (width, height): (u32, u32)) -> (Vec<[f32; 4]>, Vec<[f32; 3]>) {
    use crate::render::raster;
    use crate::render::testing::{GREY, canvas};

    let cx = TestAppContext::with_native_text();
    let text_system = cx.update(|cx| cx.text_system().clone());
    let style = SubtitleStyle::default();
    let font = SharedString::from("Helvetica");
    let laying = WindowTextSystem::new(text_system.clone());

    let mut renderer = gpui::OffscreenRenderer::new().expect("a GPU");
    let mut painter = picture_painter(&renderer, text_system.clone(), (width, height));
    paint_cues(
        cues,
        &style,
        &font,
        None,
        &mut Places::default(),
        &laying,
        &mut painter,
    );
    renderer.render(painter).expect("rendered");
    let mut gpu = Vec::new();
    renderer.read(&mut gpu);

    let paints = raster::text_overlay(
        cues,
        &style,
        &font,
        (width as f32, height as f32),
        None,
        &mut Places::default(),
        &laying,
    );
    let mut target = canvas(width as usize, height as usize, |_, _| [GREY; 3]);
    raster::draw_text(&mut target, &paints, &text_system);
    let cpu = target
        .pixels
        .iter()
        .map(|pixel| pixel.map(|sample| f32::from(sample) / 65535.0))
        .collect();
    cx.quit();
    (gpu, cpu)
}

/// How far each pixel of `pixels`, `width` across, is from mid grey, all
/// told, and the left, top, right and bottom of those a little way off it.
#[cfg(not(target_os = "windows"))]
fn ink(pixels: &[[f32; 3]], width: usize) -> (f32, [usize; 4]) {
    let grey = f32::from(crate::render::testing::GREY) / 65535.0;
    let mut extent = [usize::MAX, usize::MAX, 0, 0];
    let mut all = 0.0;
    for (at, pixel) in pixels.iter().enumerate() {
        let off: f32 = pixel.iter().map(|sample| (sample - grey).abs()).sum();
        all += off;
        if off > 0.05 {
            let (x, y) = (at % width, at / width);
            extent = [
                extent[0].min(x),
                extent[1].min(y),
                extent[2].max(x),
                extent[3].max(y),
            ];
        }
    }
    (all, extent)
}

#[cfg(not(target_os = "windows"))]
#[test]
fn subtitles_drawn_with_no_window_are_what_the_rasterizer_draws() {
    let grey = f32::from(crate::render::testing::GREY) / 65535.0;
    let lines: [(&[(i32, &str)], bool); 5] = [
        (&[(0, "Plain words, two rows of them\\Nhere")], false),
        (
            &[(0, r"{\bord3\shad2\3c&H0000FF&}Outlined, shadowed")],
            false,
        ),
        (&[(0, r"{\blur3}Blurred"), (1, r"{\an8\be2}Edges")], false),
        (
            &[(
                0,
                r"{\clip(m 0 200 l 640 360 0 360)\bord2}Clipped to a drawing",
            )],
            false,
        ),
        (&[(0, r"{\frx20\fry30\frz10}Turned")], true),
    ];
    for (lines, turned) in lines {
        let (gpu, cpu) = drawn_both_ways(&events(lines), (640, 360));
        // Premultiplied, each pixel covering what it's laid over as much
        // as its alpha says.
        for &[r, g, b, a] in &gpu {
            assert!((0.0..=1.0).contains(&a), "{lines:?}: alpha {a}");
            assert!(
                r.max(g).max(b) <= a + 1e-3,
                "{lines:?}: {r}, {g}, {b} over {a}"
            );
        }
        let over_grey: Vec<[f32; 3]> = gpu
            .iter()
            .map(|&[r, g, b, a]| [r, g, b].map(|c| c + grey * (1.0 - a)))
            .collect();
        let (gpu_ink, gpu_extent) = ink(&over_grey, 640);
        let (cpu_ink, cpu_extent) = ink(&cpu, 640);
        assert!(cpu_ink > 100.0, "{lines:?}: {cpu_ink} drawn");
        // A turned line's letters are warped into place rather than sampled
        // through the projection, and on Linux every letter's coverage is
        // corrected for gamma and contrast, as its windows draw them (up to
        // 12% more ink here; none with `ZED_FONTS_GAMMA=1` and
        // `ZED_FONTS_GRAYSCALE_ENHANCED_CONTRAST=0`): their edges differ;
        // where they show, and about how much of them, don't.
        let most = if cfg!(target_os = "macos") {
            0.03
        } else {
            0.15
        };
        if turned || cfg!(not(target_os = "macos")) {
            assert!(
                (gpu_ink / cpu_ink - 1.0).abs() < most,
                "{lines:?}: {gpu_ink}, {cpu_ink}"
            );
            for (gpu, cpu) in gpu_extent.iter().zip(cpu_extent) {
                assert!(
                    gpu.abs_diff(cpu) <= 2,
                    "{lines:?}: {gpu_extent:?}, {cpu_extent:?}"
                );
            }
        } else {
            for (at, (gpu, cpu)) in over_grey.iter().zip(&cpu).enumerate() {
                for (gpu, cpu) in gpu.iter().zip(cpu) {
                    assert!(
                        (gpu - cpu).abs() < 4e-3,
                        "{lines:?}: {gpu}, not {cpu}, at {at}"
                    );
                }
            }
        }
    }
}
