use gpui::{TestAppContext, size};

use super::*;
use crate::ass::{self as script, Dialogue, Script};
use crate::render::layout::Framing;
use crate::render::styled::tests::{FONT, spread, texts};
use crate::render::testing::{Upright, installed};

/// How many pixels a unit of outlines and shadows is in a script 640 ×
/// 360 with more `info`, shown 1280 × 720, as `framing` shows it.
fn border_units(info: &str, framing: Option<&dyn Framing>) -> (f32, f32) {
    let script = Script::parse(&format!(
        "[Script Info]\nPlayResX: 640\nPlayResY: 360\n{info}\n"
    ));
    let line = Dialogue::parse("0,0,Default,,0,0,0,,x");
    let text = script::parse(line.text, Some((&script, &line))).unwrap();
    let picture = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(1280.), px(720.)),
    };
    let place = TextPlace {
        picture,
        framing,
        visible: picture,
        area: picture,
        controls_top: None,
        as_shapes: false,
    };
    border_scale(text.styled.as_ref().unwrap(), &place)
}

#[test]
fn outlines_and_shadows_are_in_the_canvas_the_layout_or_the_videos_pixels() {
    let hd = &Upright(Some((1920.0, 1080.0)), None);
    let unknown = &Upright(None, None);
    let scaled = "ScaledBorderAndShadow: yes";
    assert_eq!(border_units(scaled, Some(hd)), (2.0, 2.0));
    assert_eq!(
        border_units("", Some(hd)),
        (1280.0 / 1920.0, 720.0 / 1080.0)
    );
    let layout = "LayoutResX: 320\nLayoutResY: 360";
    assert_eq!(border_units(layout, Some(hd)), (4.0, 2.0));
    // Without the video's size, the canvas.
    assert_eq!(border_units("", Some(unknown)), (2.0, 2.0));
    assert_eq!(border_units("", None), (2.0, 2.0));
}

#[test]
fn a_cluster_of_glyphs_is_set_apart_as_one() {
    let mut cx = TestAppContext::with_native_text();
    let spaced = cx.add_empty_window().update(|window, _| {
        let run = TextRun {
            len: 4,
            font: gpui::font(FONT),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let text = window.text_system();
        let mut line = text
            .shape_text("e\u{301}e".into(), px(20.0), &[run], None, None)
            .unwrap()
            .remove(0);
        let layout = &line.unwrapped_layout;
        let glyph = &layout.runs[0].glyphs[0];
        let at = |index, x| ShapedGlyph {
            index,
            position: point(px(x), px(0.0)),
            ..glyph.clone()
        };
        // Two glyphs of the first letter, one of its mark, and the last
        // letter's.
        let unwrapped = LineLayout {
            font_size: px(20.0),
            width: px(30.0),
            ascent: layout.ascent,
            descent: layout.descent,
            runs: vec![ShapedRun {
                font_id: layout.runs[0].font_id,
                glyphs: vec![at(0, 0.0), at(0, 5.0), at(1, 8.0), at(3, 20.0)],
            }],
            len: 4,
        };
        let shaped: &mut Arc<WrappedLineLayout> = &mut line;
        *shaped = Arc::new(WrappedLineLayout {
            unwrapped_layout: Arc::new(unwrapped),
            ..WrappedLineLayout::default()
        });
        // Two bytes into its line, all of it in the span 4 apart.
        let spaced = spaced_apart(line, 2, &[(2, 1.0), (6, 4.0)]);
        let layout = &spaced.unwrapped_layout;
        let xs: Vec<f32> = layout.runs[0]
            .glyphs
            .iter()
            .map(|glyph| f32::from(glyph.position.x))
            .collect();
        (xs, f32::from(layout.width))
    });
    cx.quit();
    assert_eq!(spaced, (vec![0.0, 5.0, 8.0, 24.0], 38.0));
}

#[test]
fn letters_set_apart_are_not_ligatures() {
    if !installed(FONT) {
        return;
    }
    let text = &texts(FONT, &[("Default", r"fi{\fsp1}fi{\fsp0}fi")])[0];
    let font = gpui::font(FONT);
    let unligated: Vec<bool> = runs(text, 0..text.text.len(), (&|_| &font, None), fill_of)
        .iter()
        .map(|run| run.font.features == FEATURES[0][1])
        .collect();
    assert_eq!(unligated, [false, true, false]);
    let glyphs = |text: &str| spread(text, 640.0)[0].1.len();
    assert_eq!((glyphs("fi"), glyphs(r"{\fsp1}fi")), (1, 2));
}
