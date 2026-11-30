use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use ffmpeg::format::Pixel;
use ffmpeg::util::color;
use ffmpeg_safe::Tags;
use gpui::TestAppContext;

use super::*;
use crate::media::Source;
use crate::subtitles::SubtitleSource;

/// The frames drawn into: 16:9.
const SIZE: (u32, u32) = (320, 180);

fn fixture(name: &str) -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

/// `text` written to a file of its own, named `name`.
fn written(name: &str, text: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("stream-server-text-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, text).unwrap();
    path
}

/// The subtitles of the file at `path`, read as they're drawn, and drawn
/// as the app draws them in its default style.
fn drawn(path: PathBuf, cx: &TestAppContext) -> DrawnText {
    let subtitles = SubtitleSource::File {
        path,
        stream: 0,
        encoding: None,
        class: None,
    };
    let media = Source::File(fixture("clip.mp4"));
    DrawnText {
        reading: Reading::start(subtitles, media, Arc::new(AtomicBool::new(false)), true),
        drawing: TextDrawing {
            text_system: cx.update(|cx| cx.text_system().clone()),
            style: SubtitleStyle::default(),
            font: "Helvetica".into(),
            always: false,
        },
    }
}

/// Over SDR video of `SIZE`, from the media's `start`.
fn overlay(text: &DrawnText, start: f64) -> TextOverlay {
    let ycbcr = YCbCr {
        matrix: Matrix::Bt709,
        full_range: false,
    };
    TextOverlay::new(text, start, (SIZE, ycbcr), Coding::of(None, SIZE.1)).unwrap()
}

/// A black NV12 frame of `SIZE`.
fn black() -> frame::Video {
    let mut frame = frame::Video::new(Pixel::NV12, SIZE.0, SIZE.1);
    for (plane, value) in [(0, 16), (1, 128)] {
        ffmpeg_safe::plane_mut(&mut frame, plane)
            .unwrap()
            .0
            .fill(value);
    }
    frame
}

/// `overlay` drawn into a black frame at `time`.
fn drawn_at(overlay: &mut TextOverlay, time: f64) -> frame::Video {
    let mut frame = black();
    overlay.draw(&mut frame, time);
    frame
}

/// How many of `frame`'s pixels in `rows` are lighter than black.
fn lit(frame: &frame::Video, rows: Range<usize>) -> usize {
    let (luma, stride) = ffmpeg_safe::plane(frame, 0).unwrap();
    rows.flat_map(|row| &luma[row * stride..][..SIZE.0 as usize])
        .filter(|&&sample| sample > 16)
        .count()
}

#[test]
fn draws_a_cue_into_frames_while_it_shows_low_in_the_picture() {
    let cx = TestAppContext::with_native_text();
    let srt = written("low.srt", "1\n00:00:01,000 --> 00:00:02,000\nHello there\n");
    let text = drawn(srt, &cx);
    // Timed from the media's start.
    let mut overlay = overlay(&text, 5.0);
    let height = SIZE.1 as usize;
    for before in [0.0, 5.5] {
        assert_eq!(
            lit(&drawn_at(&mut overlay, before), 0..height),
            0,
            "{before}"
        );
    }
    let shown = drawn_at(&mut overlay, 6.5);
    assert!(lit(&shown, height * 2 / 3..height) > 50);
    assert_eq!(lit(&shown, 0..height / 2), 0);
    // From the moment it starts.
    let mut overlay =
        TextOverlay::new(&text, 5.0, (SIZE, overlay.picture.ycbcr), overlay.coding).unwrap();
    assert!(
        lit(&drawn_at(&mut overlay, 6.0), 0..height) > 50,
        "at its start"
    );
    assert_eq!(lit(&drawn_at(&mut overlay, 7.5), 0..height), 0, "over");
    cx.quit();
}

#[test]
fn draws_a_scripts_line_where_it_places_it_as_it_styles_it() {
    let cx = TestAppContext::with_native_text();
    let script = "[Script Info]\nScriptType: v4.00+\nPlayResX: 320\nPlayResY: 180\n\n\
                  [V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, Alignment\n\
                  Style: Default,Helvetica,30,&H00FFFFFF,2\n\n\
                  [Events]\nFormat: Layer, Start, End, Style, Text\n\
                  Dialogue: 0,0:00:00.00,0:00:01.00,Default,{\\an7\\pos(10,10)\\c&H0000FF&}Top\n";
    let text = drawn(written("top.ass", script), &cx);
    let mut overlay = overlay(&text, 0.0);
    let frame = drawn_at(&mut overlay, 0.5);
    let height = SIZE.1 as usize;
    assert!(lit(&frame, 0..height / 3) > 50, "at its \\pos");
    assert_eq!(lit(&frame, height / 2..height), 0);
    // Red: more red than blue in what's drawn.
    let (chroma, stride) = ffmpeg_safe::plane(&frame, 1).unwrap();
    let (mut cb, mut cr) = (0u32, 0u32);
    for row in chroma.chunks(stride).take(height / 2) {
        for pair in row[..SIZE.0 as usize].chunks(2) {
            cb += u32::from(pair[0]);
            cr += u32::from(pair[1]);
        }
    }
    assert!(cr > cb, "{cr} > {cb}");
    cx.quit();
}

/// Over frames of `SIZE` of a source of `pixels`, encoded as `matrix` has
/// it.
fn over(text: &DrawnText, pixels: (u32, u32), matrix: Matrix) -> TextOverlay {
    let ycbcr = YCbCr {
        matrix,
        full_range: false,
    };
    TextOverlay::new(text, 0.0, (pixels, ycbcr), Coding::of(None, SIZE.1)).unwrap()
}

#[test]
fn draws_a_scripts_outlines_in_the_sources_pixels() {
    let cx = TestAppContext::with_native_text();
    let script = "[Script Info]\nScriptType: v4.00+\nPlayResX: 320\nPlayResY: 180\n\
                  ScaledBorderAndShadow: no\n\n\
                  [V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, \
                  OutlineColour, BorderStyle, Outline, Shadow, Alignment\n\
                  Style: Default,Helvetica,30,&H00FFFFFF,&H00FFFFFF,1,6,0,5\n\n\
                  [Events]\nFormat: Layer, Start, End, Style, Text\n\
                  Dialogue: 0,0:00:00.00,0:00:01.00,Default,Wide\n";
    let text = drawn(written("outlined.ass", script), &cx);
    let height = SIZE.1 as usize;
    let lit_over = |pixels| {
        lit(
            &drawn_at(&mut over(&text, pixels, Matrix::Bt709), 0.5),
            0..height,
        )
    };
    // Six of the source's pixels: a sixth as thick, scaled down to SIZE.
    let (as_shown, scaled_down) = (lit_over(SIZE), lit_over((1920, 1080)));
    assert!(as_shown > scaled_down + 100, "{as_shown} > {scaled_down}");
    cx.quit();
}

#[test]
fn carries_a_scripts_colors_into_the_sources_matrix() {
    let cx = TestAppContext::with_native_text();
    let script = "[Script Info]\nScriptType: v4.00+\nPlayResX: 320\nPlayResY: 180\n\
                  YCbCr Matrix: TV.601\n\n\
                  [V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, Alignment\n\
                  Style: Default,Helvetica,40,&H000000FF,5\n\n\
                  [Events]\nFormat: Layer, Start, End, Style, Text\n\
                  Dialogue: 0,0:00:00.00,0:00:01.00,Default,Red\n";
    let text = drawn(written("matrix.ass", script), &cx);
    let chroma = |matrix| {
        let frame = drawn_at(&mut over(&text, SIZE, matrix), 0.5);
        ffmpeg_safe::plane(&frame, 1).unwrap().0.to_vec()
    };
    // Chosen for BT.601: as they are over it, carried into BT.709.
    assert!(chroma(Matrix::Bt601) != chroma(Matrix::Bt709));
    cx.quit();
}

#[test]
fn draws_what_shows_again_only_when_it_changes() {
    let cx = TestAppContext::with_native_text();
    let srt = "1\n00:00:01,000 --> 00:00:02,000\nOne\n\n2\n00:00:01,500 --> 00:00:03,000\nTwo\n";
    let text = drawn(written("changes.srt", srt), &cx);
    let mut overlay = overlay(&text, 0.0);
    let shown = |overlay: &TextOverlay| Arc::clone(&overlay.drawn.as_ref().unwrap().0);
    let patches = |overlay: &TextOverlay| overlay.drawn.as_ref().unwrap().1.as_ptr();
    drawn_at(&mut overlay, 1.1);
    let first = shown(&overlay);
    let laid = patches(&overlay);
    assert_eq!(first.len(), 1);
    drawn_at(&mut overlay, 1.4);
    assert!(Arc::ptr_eq(&first, &shown(&overlay)), "the same");
    assert_eq!(patches(&overlay), laid, "not drawn again");
    let both = drawn_at(&mut overlay, 1.6);
    assert_eq!(shown(&overlay).len(), 2);
    let alone = drawn_at(&mut overlay, 2.5);
    assert_eq!(shown(&overlay).len(), 1);
    let height = SIZE.1 as usize;
    assert!(lit(&both, 0..height) > lit(&alone, 0..height), "two lines");
    cx.quit();
}

#[test]
fn leaves_frames_it_cant_draw_into_as_they_are() {
    let cx = TestAppContext::with_native_text();
    let srt = written("formats.srt", "1\n00:00:00,000 --> 00:00:01,000\nHello\n");
    let text = drawn(srt, &cx);
    let mut overlay = overlay(&text, 0.0);
    let mut frame = frame::Video::new(Pixel::YUV420P, SIZE.0, SIZE.1);
    ffmpeg_safe::plane_mut(&mut frame, 0).unwrap().0.fill(16);
    overlay.draw(&mut frame, 0.5);
    let (luma, _) = ffmpeg_safe::plane(&frame, 0).unwrap();
    assert!(luma.iter().all(|&sample| sample == 16));
    assert!(overlay.drawn.is_none(), "not laid out");
    cx.quit();
}

#[test]
fn takes_subtitles_that_cant_be_read_to_be_none() {
    let cx = TestAppContext::with_native_text();
    let text = drawn(fixture("missing.srt"), &cx);
    let made = TextOverlay::new(
        &text,
        0.0,
        (SIZE, source_ycbcr(&tags(0, 0), 180)),
        Coding::of(None, 180),
    );
    assert!(made.is_err());
    cx.quit();
}

/// Tags of a matrix and range, as FFmpeg numbers them.
fn tags(space: u32, range: u32) -> Tags {
    Tags {
        range,
        space,
        primaries: 0,
        transfer: 0,
    }
}

#[test]
fn takes_the_sources_matrix_as_the_player_does() {
    let ycbcr = |space: color::Space, range: color::Range, height| {
        let tags = tags(
            ffi::AVColorSpace::from(space) as u32,
            ffi::AVColorRange::from(range) as u32,
        );
        let ycbcr = source_ycbcr(&tags, height);
        (ycbcr.matrix, ycbcr.full_range)
    };
    use color::{Range, Space};
    assert_eq!(
        ycbcr(Space::BT709, Range::MPEG, 480),
        (Matrix::Bt709, false)
    );
    assert_eq!(ycbcr(Space::FCC, Range::JPEG, 480), (Matrix::Fcc, true));
    assert_eq!(
        ycbcr(Space::SMPTE240M, Range::MPEG, 1080),
        (Matrix::Smpte240M, false)
    );
    assert_eq!(
        ycbcr(Space::BT2020NCL, Range::MPEG, 2160),
        (Matrix::Bt2020, false)
    );
    assert_eq!(
        ycbcr(Space::BT2020CL, Range::MPEG, 2160),
        (Matrix::Bt2020, false)
    );
    assert_eq!(
        ycbcr(Space::BT470BG, Range::MPEG, 1080),
        (Matrix::Bt601, false)
    );
    // Unsaid: by its height.
    assert_eq!(
        ycbcr(Space::Unspecified, Range::Unspecified, 720),
        (Matrix::Bt709, false)
    );
    assert_eq!(
        ycbcr(Space::Unspecified, Range::Unspecified, 719),
        (Matrix::Bt601, false)
    );
}

#[test]
fn makes_a_tile_where_its_first_drawn_into_cut_at_the_frames_edge() {
    let coding = Coding::of(None, 70);
    let mut tiles = Tiles::new((100, 70), coding);
    assert_eq!(tiles.size(), (100, 70));
    tiles.blend(1, 2, [1.0; 3], 1.0);
    // Laid over what's there.
    tiles.blend(99, 69, [1.0, 0.0, 0.0], 1.0);
    tiles.blend(99, 69, [0.0, 0.0, 1.0], 0.5);
    // Nothing, and past the frame.
    tiles.blend(70, 2, [1.0; 3], 0.0);
    tiles.blend(100, 2, [1.0; 3], 1.0);
    tiles.blend(2, 70, [1.0; 3], 1.0);
    let patches = tiles.patches();
    let boxes: Vec<_> = patches
        .iter()
        .map(|patch| (patch.x, patch.y, patch.width, patch.height))
        .collect();
    assert_eq!(boxes, [(0, 0, 64, 64), (64, 64, 36, 6)]);
    for patch in &patches {
        assert_eq!(patch.pixels.len(), patch.width * patch.height);
    }
    let lit: Vec<_> = patches[0]
        .pixels
        .iter()
        .enumerate()
        .filter(|(_, pixel)| pixel[3] > 0.0)
        .map(|(at, &pixel)| (at, pixel))
        .collect();
    assert_eq!(lit, [(2 * 64 + 1, coding.ycbcr([1.0, 1.0, 1.0, 1.0]))]);
    let corner = *patches[1].pixels.last().unwrap();
    assert_eq!(corner, coding.ycbcr([0.5, 0.0, 0.5, 1.0]));
}

#[test]
fn takes_colors_to_the_frames_signal() {
    let tiles = Tiles::new((2, 2), Coding::of(None, 2));
    assert_eq!(tiles.signal([0.25, 0.5, 1.0]), [0.25, 0.5, 1.0]);
    let pq = crate::encode::Colors::HDR10;
    let tiles = Tiles::new((2, 2), Coding::of(Some(&pq), 2160));
    let [r, g, b] = tiles.signal([1.0; 3]);
    // Graphics white, 203 nits, well below PQ's top.
    assert!((0.5..0.6).contains(&r) && (r - g).abs() < 1e-3 && (r - b).abs() < 1e-3);
}
