//! Screenshots drawn with no window, which needs a GPU.

use crate::media::canvas::tests::canvas;

use super::*;

#[test]
fn a_screenshots_subtitles_show_where_the_player_shows_them() {
    if let Err(err) = gpui::OffscreenRenderer::new() {
        skipped::skip(skipped::Need::Gpu, &format!("no GPU here ({err:#})"));
        return;
    }
    // Upright: the bitmap high across the middle, the text at the bottom,
    // nothing between.
    let upright = subtitled((640, 360), 0);
    let at = |picture: &Canvas, x: usize, y: usize| picture.pixels[y * picture.width + x];
    assert_eq!(at(&upright, 320, 54), [65535, 0, 0]);
    assert_eq!(at(&upright, 100, 54), [32768; 3]);
    assert!(inked(&upright, 270..360) > 200, "text at the bottom");
    assert_eq!(inked(&upright, 80..240), 0);

    // A quarter turn clockwise: the bitmap turns with the picture, onto
    // its right, and the text stays at the bottom of the picture as it
    // shows.
    let turned = subtitled((640, 360), 1);
    assert_eq!((turned.width, turned.height), (360, 640));
    assert_eq!(at(&turned, 306, 320), [65535, 0, 0]);
    assert_eq!(at(&turned, 306, 100), [32768; 3]);
    assert!(inked(&turned, 560..640) > 200, "text at the bottom");
    assert_eq!(inked(&turned, 0..150), 0);
}

/// Which of `picture`'s pixels in `rows` aren't mid grey.
fn inked(picture: &Canvas, rows: std::ops::Range<usize>) -> usize {
    rows.flat_map(|y| &picture.pixels[y * picture.width..(y + 1) * picture.width])
        .filter(|pixel| **pixel != [32768; 3])
        .count()
}

/// A grey picture `width` × `height` as it shows turned `turns` quarter
/// turns clockwise, with a red bitmap across the middle half of its
/// decoded picture, a tenth of the way down, and a line of text over it,
/// as a screenshot draws them.
fn subtitled((width, height): (u32, u32), turns: i32) -> Canvas {
    let cx = gpui::TestAppContext::with_native_text();
    let red = subtitles::bitmap::Image::from_bgra(2, 2, [[0, 0, 255, 255]; 4].concat()).unwrap();
    let pgs = subtitles::CueContent {
        texts: Vec::new(),
        bitmaps: vec![subtitles::Bitmap {
            image: red,
            rect: [0.25, 0.1, 0.5, 0.1],
            fitted: None,
        }],
    };
    let words = subtitles::CueContent {
        texts: subtitles::text::parse_plain("Words").into_iter().collect(),
        bitmaps: Vec::new(),
    };
    let subtitles = Subtitles {
        cues: [pgs, words].map(Arc::new).into(),
        style: SubtitleStyle::default(),
        font: "Helvetica".into(),
        text_system: cx.update(|cx| cx.text_system().clone()),
    };
    let adjustments = Adjustments {
        orientation: Orientation::new(turns, false),
        ..Adjustments::default()
    };
    let framing = Framing::new((width, height), Orientation::UPRIGHT, &adjustments).unwrap();
    let grey = 32768;
    let picture = canvas(width as usize, height as usize, |_, _| [grey; 3]);
    let mut picture = picture.framed(&framing);
    let size = (picture.width, picture.height);
    let drawn = subtitles.drawn(&framing, size).unwrap().expect("drawn");
    assert_eq!(drawn.len(), size.0 * size.1);
    picture.lay_over(&drawn);
    cx.quit();
    picture
}
