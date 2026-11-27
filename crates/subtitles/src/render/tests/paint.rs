use gpui::TestAppContext;

use super::*;
use crate::ass::{self, Dialogue, Script};
use crate::cue::CueContent;
use crate::render::testing::{Known, Turned};
use crate::text::parse_plain;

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
        (rect, ContentTransform::IDENTITY)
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
        let (hd, sd) = (&Known(Some((1920.0, 1080.0))), &Known(Some((720.0, 480.0))));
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
