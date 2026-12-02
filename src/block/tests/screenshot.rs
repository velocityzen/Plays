use std::fs;

use gpui::TestAppContext;

use super::*;
use crate::files::test_folder;
use crate::media::Source;
use crate::media::tests::{http, stream_media};
use crate::settings::Settings;
use crate::testing;

fn canvas(width: usize, height: usize, pixel: impl Fn(usize, usize) -> [u16; 3]) -> Canvas {
    Canvas {
        width,
        height,
        pixels: (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| pixel(x, y))
            .collect(),
        hdr: None,
    }
}

#[test]
fn names_files_by_media_and_position() {
    assert_eq!(file_name("movie.mkv", 5025.678), "movie 01-23-45.678");
    assert_eq!(file_name("a.b.mp4", 0.0), "a.b 00-00-00.000");
    assert_eq!(file_name("clip", 59.9996), "clip 00-01-00.000");
    assert_eq!(file_name("live?id=3", 1.5), "live-id=3 00-00-01.500");
    assert_eq!(file_name("", 1.0), "Plays 00-00-01.000");
}

#[test]
fn saves_without_replacing() {
    let folder = crate::files::test_folder("shots");
    let first = save(&folder, "clip 00-00-01.000", "png", b"one").unwrap();
    let second = save(&folder, "clip 00-00-01.000", "png", b"two").unwrap();
    assert_eq!(first.file_name().unwrap(), "clip 00-00-01.000.png");
    assert_eq!(second.file_name().unwrap(), "clip 00-00-01.000 2.png");
    assert_eq!(fs::read(&first).unwrap(), b"one");
    assert_eq!(fs::read(&second).unwrap(), b"two");
}

#[test]
fn frames_the_picture_as_it_shows() {
    // A 4 x 2 picture whose pixels say where they are.
    let picture = || canvas(4, 2, |x, y| [x as u16, y as u16, 0]);
    let at = |canvas: &Canvas, x: usize, y: usize| canvas.pixels[y * canvas.width + x];
    let framing = |turns, mirrored| {
        let adjustments = Adjustments {
            orientation: Orientation::new(turns, mirrored),
            ..Adjustments::default()
        };
        Framing::new((4, 2), Orientation::UPRIGHT, &adjustments).unwrap()
    };
    let plain = picture().framed(&framing(0, false));
    assert_eq!(plain.pixels, picture().pixels);
    // A quarter turn clockwise: the top left shows the bottom left.
    let turned = picture().framed(&framing(1, false));
    assert_eq!((turned.width, turned.height), (2, 4));
    assert_eq!(at(&turned, 0, 0), [0, 1, 0]);
    assert_eq!(at(&turned, 1, 0), [0, 0, 0]);
    assert_eq!(at(&turned, 0, 3), [3, 1, 0]);
    let mirrored = picture().framed(&framing(0, true));
    assert_eq!(at(&mirrored, 0, 0), [3, 0, 0]);
    assert_eq!(at(&mirrored, 3, 1), [0, 1, 0]);
    // Cropped square: the middle two columns.
    let square = Framing::new(
        (4, 2),
        Orientation::UPRIGHT,
        &Adjustments {
            crop: Some(crate::block::framing::CROPS[0]),
            ..Adjustments::default()
        },
    )
    .unwrap();
    let cropped = picture().framed(&square);
    assert_eq!((cropped.width, cropped.height), (2, 2));
    assert_eq!(at(&cropped, 0, 0), [1, 0, 0]);
    assert_eq!(at(&cropped, 1, 1), [2, 1, 0]);
}

#[test]
fn subtitles_are_laid_over_the_picture_as_they_cover_it() {
    let half = 32768;
    let mut picture = canvas(3, 1, |_, _| [half; 3]);
    // Red covering half a pixel, premultiplied; nothing; white.
    picture.lay_over(&[[0.5, 0.0, 0.0, 0.5], [0.0; 4], [1.0; 4]]);
    let near = |pixel: [u16; 3], expected: [f32; 3]| {
        pixel
            .iter()
            .zip(expected)
            .all(|(&sample, expected)| (f32::from(sample) / 65535.0 - expected).abs() < 1e-3)
    };
    assert!(
        near(picture.pixels[0], [0.75, 0.25, 0.25]),
        "{:?}",
        picture.pixels[0]
    );
    assert_eq!(picture.pixels[1], [half; 3]);
    assert_eq!(picture.pixels[2], [65535; 3]);
}

#[test]
fn subtitles_over_hdr_are_at_reference_white() {
    let mut picture = canvas(2, 1, |_, _| [0; 3]);
    picture.hdr = Some(Transfer::Pq);
    // White, and white covering half a pixel, premultiplied.
    picture.lay_over(&[[1.0; 4], [0.5; 4]]);
    let reference = 0.5806 * 65535.0;
    for (pixel, alpha) in picture.pixels.iter().zip([1.0, 0.5]) {
        assert!(
            pixel
                .iter()
                .all(|&sample| (f32::from(sample) - reference * alpha).abs() < 100.0),
            "{pixel:?} at {alpha}"
        );
    }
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

/// Which of `picture`'s pixels in `rows` aren't mid grey.
fn inked(picture: &Canvas, rows: std::ops::Range<usize>) -> usize {
    rows.flat_map(|y| &picture.pixels[y * picture.width..(y + 1) * picture.width])
        .filter(|pixel| **pixel != [32768; 3])
        .count()
}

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

#[test]
fn a_screenshot_with_no_subtitles_draws_none() {
    let cx = gpui::TestAppContext::with_native_text();
    let subtitles = Subtitles {
        cues: Showing::default(),
        style: SubtitleStyle::default(),
        font: "Helvetica".into(),
        text_system: cx.update(|cx| cx.text_system().clone()),
    };
    let framing = Framing::new((64, 36), Orientation::UPRIGHT, &Adjustments::default()).unwrap();
    assert!(subtitles.drawn(&framing, (64, 36)).unwrap().is_none());
    cx.quit();
}

#[test]
fn encodes_png_and_jpeg() {
    let picture = canvas(16, 8, |x, y| [x as u16 * 4000, y as u16 * 8000, 30000]);
    let read = |bytes: Vec<u8>| {
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();
        (reader.info().clone(), pixels)
    };
    let (info, pixels) = read(picture.encode(&ScreenshotSettings::default()).unwrap());
    assert_eq!((info.width, info.height), (16, 8));
    assert_eq!(
        (info.color_type, info.bit_depth),
        (png::ColorType::Rgb, png::BitDepth::Eight)
    );
    assert!(info.srgb.is_some() && info.coding_independent_code_points.is_none());
    // The last pixel of the first row: x 15, y 0.
    let last = 15 * 3;
    assert_eq!(&pixels[last..last + 3], &[233, 0, 117]);

    let mut hdr = canvas(16, 8, |_, _| [40000; 3]);
    hdr.hdr = Some(Transfer::Hlg);
    let (info, pixels) = read(hdr.encode(&ScreenshotSettings::default()).unwrap());
    assert_eq!(info.bit_depth, png::BitDepth::Sixteen);
    let cicp = info.coding_independent_code_points.expect("a cICP chunk");
    assert_eq!(
        [
            cicp.color_primaries,
            cicp.transfer_function,
            cicp.matrix_coefficients
        ],
        [9, 18, 0]
    );
    assert!(cicp.is_video_full_range_image);
    assert_eq!(u16::from_be_bytes([pixels[0], pixels[1]]), 40000);

    let jpeg_settings = ScreenshotSettings {
        format: ScreenshotFormat::Jpeg,
        ..ScreenshotSettings::default()
    };
    let jpeg = picture.encode(&jpeg_settings).unwrap();
    let decoded = image::load_from_memory(&jpeg).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (16, 8));
}

#[gpui::test]
fn a_live_stream_is_screenshotted_as_it_shows(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let folder = test_folder("live-screenshots");
    let _ = fs::remove_dir_all(&folder);
    cx.update(|_, cx| Settings::update(cx, false, |s| s.screenshots.folder = Some(folder.clone())));
    let served = test_folder("live-screenshotted");
    let _ = fs::remove_dir_all(&served);
    fs::create_dir_all(&served).unwrap();
    for file in fs::read_dir(stream_media().join("hls")).unwrap() {
        let file = file.unwrap().path();
        fs::copy(&file, served.join(file.file_name().unwrap())).unwrap();
    }
    let addr = http::serve(served.clone(), None);
    let source = Source::parse_url(&format!("http://{addr}/live.m3u8")).unwrap();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_sources(vec![source], cx)
        })
        .unwrap();
    let players = |cx: &TestAppContext| {
        window
            .read_with(cx, |player_window, _| player_window.players())
            .unwrap()
    };
    assert!(
        testing::wait_until(&mut cx, |cx| players(cx).len() == 1),
        "it opens"
    );
    let block = players(&cx).remove(0);
    let showing = testing::wait_until(&mut cx, |cx| {
        testing::all_started(window, 1, cx)
            && block.read_with(cx, |view, _| view.player().frame().is_some())
    });
    assert!(showing, "it plays");
    let size = block.read_with(&cx, |view, _| {
        assert!(view.player().is_live());
        view.player().frame().unwrap().size()
    });

    // Gone from the server, as a live stream's past is: it can't be opened
    // again where it was.
    fs::remove_file(served.join("live.m3u8")).unwrap();
    block.update_in(&mut cx, |view, window, cx| view.take_screenshot(window, cx));
    let saved = || fs::read_dir(&folder).map_or(0, |files| files.count());
    let said = testing::wait_until(&mut cx, |cx| {
        saved() == 1 && block.read_with(cx, |view, _| view.noted().is_some())
    });
    let note = block.read_with(&cx, |view, _| view.noted());
    assert!(said, "saved: {note:?}");
    let note = note.unwrap();
    assert!(note.starts_with("Screenshot saved"), "{note}");
    let file = fs::read_dir(&folder)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let shot = image::open(&file).unwrap();
    assert_eq!(
        (shot.width(), shot.height()),
        size,
        "at the size it plays at"
    );
    let _ = fs::remove_dir_all(&folder);
    let _ = fs::remove_dir_all(&served);
}
