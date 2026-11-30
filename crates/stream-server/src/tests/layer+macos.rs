use std::cell::RefCell;
use std::collections::HashMap;

use ffmpeg::ffi::AVColorSpace::AVCOL_SPC_BT2020_NCL;
use ffmpeg::ffi::AVColorTransferCharacteristic::{AVCOL_TRC_ARIB_STD_B67, AVCOL_TRC_SMPTE2084};
use gpui::{TestAppContext, WindowTextSystem};
use hegel::TestCase;
use hegel::generators as gs;
use subtitles::render::{Places, raster};
use subtitles::text::parse_plain;
use subtitles::{CueContent, Matrix, Rgb, Showing, SubtitleEdge, SubtitleStyle, YCbCr};

use super::*;
use crate::blend::{self, Tiles};
use crate::encode::Colors;
use crate::text::Picture;

/// The frames drawn into, odd sizes too, whose last chroma samples cover
/// fewer pixels: a layer each.
const SIZES: [(u32, u32); 4] = [(16, 10), (48, 26), (30, 64), (17, 11)];

thread_local! {
    /// A layer of each size, its GPU made once for every test on the
    /// thread.
    static LAYERS: RefCell<HashMap<(u32, u32), Layer>> = RefCell::default();
}

/// How frames are coded: SDR in BT.709 and BT.601, and HDR10 and HLG.
fn codings() -> Vec<Coding> {
    let bt2020 = |transfer| Colors {
        primaries: None,
        transfer: Some(transfer),
        space: Some(AVCOL_SPC_BT2020_NCL),
    };
    vec![
        Coding::of(None, 1080),
        Coding::of(Some(&Colors::default()), 480),
        Coding::of(Some(&bt2020(AVCOL_TRC_SMPTE2084)), 2160),
        Coding::of(Some(&bt2020(AVCOL_TRC_ARIB_STD_B67)), 2160),
    ]
}

/// A frame of `size`, P010 if `ten_bit`, else NV12, each of its samples
/// from `code`, as many as there are codes.
fn filled(size: (u32, u32), ten_bit: bool, mut code: impl FnMut() -> u16) -> frame::Video {
    let format = if ten_bit { Pixel::P010LE } else { Pixel::NV12 };
    let mut frame = frame::Video::new(format, size.0, size.1);
    for plane in 0..2 {
        let rows = if plane == 0 {
            size.1
        } else {
            size.1.div_ceil(2)
        } as usize;
        let (data, stride) = ffmpeg_safe::plane_mut(&mut frame, plane).unwrap();
        for row in data.chunks_mut(stride).take(rows) {
            if ten_bit {
                for sample in row.as_chunks_mut::<2>().0 {
                    *sample = (code() << 6).to_le_bytes();
                }
            } else {
                row.fill_with(|| code() as u8);
            }
        }
    }
    frame
}

/// Each sample of `frame`'s planes, as many as hold its pixels: luma's,
/// then chroma's.
fn samples(frame: &frame::Video) -> Vec<u16> {
    let ten_bit = frame.format() == Pixel::P010LE;
    let (width, height) = (frame.width() as usize, frame.height() as usize);
    let mut samples = Vec::new();
    for (plane, (across, rows)) in [(width, height), (width.div_ceil(2) * 2, height.div_ceil(2))]
        .into_iter()
        .enumerate()
    {
        let (data, stride) = ffmpeg_safe::plane(frame, plane).unwrap();
        for row in data.chunks(stride).take(rows) {
            if ten_bit {
                let row = row.as_chunks::<2>().0;
                samples.extend(row[..across].iter().map(|&s| u16::from_le_bytes(s) >> 6));
            } else {
                samples.extend(row[..across].iter().map(|&s| u16::from(s)));
            }
        }
    }
    samples
}

/// Whether each of `made`'s samples is within `codes` of `expected`'s.
fn within(made: &frame::Video, expected: &frame::Video, codes: u16) -> Result<(), String> {
    let (made, expected) = (samples(made), samples(expected));
    match made
        .iter()
        .zip(&expected)
        .position(|(a, b)| a.abs_diff(*b) > codes)
    {
        None => Ok(()),
        Some(at) => Err(format!(
            "sample {at} is {}, not {}, of {}",
            made[at],
            expected[at],
            made.len()
        )),
    }
}

/// `images` blended into `frame` as the CPU blends them, and as the GPU
/// does, by a layer of the frame's size.
fn blended_both_ways(
    frame: &frame::Video,
    images: &[Image],
    placement: ((u32, u32), [f64; 2]),
    coding: &Coding,
) -> (frame::Video, frame::Video) {
    let size = (frame.width(), frame.height());
    let mut cpu = frame.clone();
    let patches: Vec<_> = images
        .iter()
        .filter_map(|image| {
            blend::patch(image, placement, (size.0 as usize, size.1 as usize), coding)
        })
        .collect();
    blend::blend(&mut cpu, &patches);
    let mut gpu = frame.clone();
    LAYERS.with_borrow_mut(|layers| {
        let layer = layers.entry(size).or_insert_with(|| Layer::new(size));
        let set = layer.draws as u64;
        layer.draw_images(Drawn::Set(set), images, placement, coding);
        layer.blend_into(&mut gpu).unwrap();
    });
    (gpu, cpu)
}

/// Whatever a display set's image, its palette and where its canvas goes,
/// the GPU scales and blends it into any frame within a code of the CPU.
#[hegel::test]
fn any_image_is_blended_within_a_code_of_the_cpus_blend(tc: TestCase) {
    let size = tc.draw(gs::sampled_from(SIZES.to_vec()));
    let ten_bit = tc.draw(gs::booleans());
    let coding = tc.draw(gs::sampled_from(codings()));
    let most = if ten_bit { 1023 } else { 255 };
    let frame = filled(size, ten_bit, || {
        tc.draw(gs::integers::<u16>().max_value(most))
    });
    let canvas = (
        tc.draw(gs::integers::<u32>().min_value(4).max_value(80)),
        tc.draw(gs::integers::<u32>().min_value(4).max_value(80)),
    );
    let across = tc.draw(gs::sampled_from(vec![
        [0.0, 1.0],
        [0.125, 0.75],
        [-0.25, 1.5],
    ]));
    let (width, height) = (
        tc.draw(gs::integers::<usize>().min_value(1).max_value(24)),
        tc.draw(gs::integers::<usize>().min_value(1).max_value(24)),
    );
    let colors = tc.draw(gs::integers::<usize>().min_value(1).max_value(6));
    // Some past the palette, which are clear.
    let index = || gs::integers::<u8>().max_value(colors as u8 + 1);
    let image = Image {
        x: tc.draw(
            gs::integers::<i32>()
                .min_value(-6)
                .max_value(canvas.0 as i32),
        ),
        y: tc.draw(
            gs::integers::<i32>()
                .min_value(-6)
                .max_value(canvas.1 as i32),
        ),
        width,
        height,
        indices: (0..width * height).map(|_| tc.draw(index())).collect(),
        palette: (0..colors)
            .map(|_| tc.draw(gs::integers::<u32>()))
            .collect(),
    };
    let (gpu, cpu) = blended_both_ways(&frame, &[image], (canvas, across), &coding);
    if let Err(err) = within(&gpu, &cpu, 1) {
        panic!("{err}");
    }
}

/// A DVD's two subpictures, a line at the top and one at the bottom; and
/// two overlapping, the second over the first, whose luma is within a code
/// of the CPU's. Their chroma is taken from the pixels as they're laid over
/// each other, where the CPU averaged each image's apart.
#[test]
fn a_sets_images_are_each_blended_within_a_code_of_the_cpus_blend() {
    let line = |x, y| Image {
        x,
        y,
        width: 40,
        height: 6,
        indices: (0..240).map(|at| (at % 5 % 3) as u8).collect(),
        palette: vec![0, 0xFFFF_FFFF, 0x8000_0000],
    };
    let frame = filled((48, 26), false, || 100);
    let placement = ((48, 26), [0.0, 1.0]);
    let luma = |frame: &frame::Video| samples(frame)[..48 * 26].to_vec();
    for coding in codings() {
        let apart = [line(4, 1), line(4, 17)];
        let (gpu, cpu) = blended_both_ways(&frame, &apart, placement, &coding);
        within(&gpu, &cpu, 1).unwrap();
        assert_ne!(samples(&gpu), samples(&frame), "drawn");
        let overlapping = [line(4, 1), line(5, 4)];
        let (gpu, cpu) = blended_both_ways(&frame, &overlapping, placement, &coding);
        let off = luma(&gpu)
            .iter()
            .zip(luma(&cpu))
            .position(|(a, b)| a.abs_diff(b) > 1);
        assert_eq!(off, None, "{:?}", coding.transfer);
    }
}

/// A frame of an odd size is blended into to its last row and column,
/// whose chroma samples cover a pixel or two.
#[test]
fn odd_frames_are_blended_into_to_their_edges() {
    let whole = Image {
        x: 0,
        y: 0,
        width: 17,
        height: 11,
        indices: (0..187).map(|at| (at % 3) as u8).collect(),
        palette: vec![0xFFFF_FFFF, 0xC0E0_4010, 0x6010_80F0],
    };
    for ten_bit in [false, true] {
        let frame = filled((17, 11), ten_bit, || if ten_bit { 400 } else { 100 });
        let coding = codings()[if ten_bit { 2 } else { 0 }];
        let (gpu, cpu) = blended_both_ways(
            &frame,
            std::slice::from_ref(&whole),
            ((17, 11), [0.0, 1.0]),
            &coding,
        );
        within(&gpu, &cpu, 1).unwrap();
        let (drawn, under) = (samples(&gpu), samples(&frame));
        assert!(
            drawn.iter().zip(&under).all(|(a, b)| a != b),
            "every sample drawn"
        );
    }
}

/// Frames go into pixel buffers as they are, whatever their buffers'
/// strides.
#[test]
fn frames_are_copied_into_pixel_buffers_as_they_are() {
    for ten_bit in [false, true] {
        let mut next = 0u16;
        let frame = filled((30, 18), ten_bit, || {
            next = (next + 37) % 1000;
            if ten_bit { next } else { next % 256 }
        });
        let frames = Frames::new(frame.format(), (30, 18)).unwrap();
        assert_eq!(frames.ten_bit(), ten_bit);
        let buffer = frames.copied(&frame).unwrap();
        let mut back = filled((30, 18), ten_bit, || 0);
        copy(&buffer, ten_bit, |plane, row, bytes| {
            let (data, stride) = ffmpeg_safe::plane_mut(&mut back, plane)?;
            data.get_mut(row * stride..)?
                .get_mut(..bytes.len())?
                .copy_from_slice(bytes);
            Some(())
        })
        .unwrap();
        assert_eq!(samples(&back), samples(&frame), "ten bits: {ten_bit}");
        // Nor into one of another size.
        let small = filled((16, 10), ten_bit, || 0);
        assert!(frames.copied(&small).is_err());
    }
    assert!(Frames::new(Pixel::YUV420P, (30, 18)).is_err());
}

/// Nothing shows until something's drawn, and a frame it's blended into
/// then is as it was.
#[test]
fn a_layer_with_nothing_drawn_leaves_frames_as_they_are() {
    let mut layer = Layer::new((16, 10));
    assert!(!layer.shows());
    let frame = filled((16, 10), false, || 77);
    let mut blended = frame.clone();
    layer.blend_into(&mut blended).unwrap();
    assert_eq!(samples(&blended), samples(&frame));
    assert!(!layer.show(&Drawn::Set(1)), "nothing held");
    layer.clear();
    assert!(!layer.shows());
}

/// What's drawn is bounded by its drawn pixels, which alone are blended
/// into frames: an image's, but for its clear border.
#[test]
fn a_layer_finds_the_bounds_of_whats_drawn() {
    let mut layer = Layer::new((16, 10));
    let bordered = Image {
        x: 4,
        y: 2,
        width: 6,
        height: 5,
        indices: (0..30)
            .map(|at| u8::from(at % 6 != 0 && at / 6 != 4))
            .collect(),
        palette: vec![0, 0x80FF_FFFF],
    };
    let coding = Coding::of(None, 10);
    layer.draw_images(Drawn::Set(1), &[bordered], ((16, 10), [0.0, 1.0]), &coding);
    let drawn = layer.gpu.as_ref().and_then(|gpu| gpu.drawn);
    assert_eq!(drawn, Some([5, 2, 10, 6]));
}

/// An image all of whose pixels are clear shows, but nothing's blended in:
/// no pass is run.
#[test]
fn a_layer_drawn_clear_blends_nothing() {
    let mut layer = Layer::new((16, 10));
    let clear = Image {
        x: 2,
        y: 2,
        width: 4,
        height: 4,
        indices: vec![0; 16],
        palette: vec![0x00FF_FFFF],
    };
    let coding = Coding::of(None, 10);
    layer.draw_images(Drawn::Set(1), &[clear], ((16, 10), [0.0, 1.0]), &coding);
    assert!(layer.shows());
    let frames = Frames::new(Pixel::NV12, (16, 10)).unwrap();
    let buffer = frames.copied(&filled((16, 10), false, || 77)).unwrap();
    assert!(layer.blend(&buffer, false).unwrap().is_none());
}

/// Text drawn by gpui's renderer is blended in within a code of the CPU's
/// raster: in SDR, and in HDR where nothing's drawn under a glyph's fill
/// but its color, but for an outline's edge, which they sample apart by
/// two codes of HLG's white. Where a fill meets an outline of another
/// color, gpui blends them in sRGB before they're taken to PQ or HLG, as
/// the player and screenshots do, where the CPU blended them after.
#[test]
fn text_is_blended_within_a_code_of_the_cpus() {
    let cx = TestAppContext::with_native_text();
    let fonts = cx.update(|cx| cx.text_system().clone());
    let text_system = WindowTextSystem::new(Arc::clone(&fonts));
    let size = (320, 180);
    let showing: Showing = Arc::from(vec![Arc::new(CueContent {
        texts: vec![parse_plain("Hello there").unwrap()],
        bitmaps: Vec::new(),
    })]);
    let picture = Picture::new(
        size,
        YCbCr {
            matrix: Matrix::Bt709,
            full_range: false,
        },
    );
    let font = "Helvetica".into();
    let outlined = SubtitleStyle::default();
    let plain = SubtitleStyle {
        edge: SubtitleEdge::None,
        ..outlined.clone()
    };
    let one_color = SubtitleStyle {
        edge_color: outlined.color,
        ..outlined.clone()
    };
    // Each of red, green and blue apart from luma.
    let colored = SubtitleStyle {
        color: Rgb(0x00FF_C020),
        edge_color: Rgb(0x0020_50C0),
        ..outlined.clone()
    };
    let colored_plain = SubtitleStyle {
        edge: SubtitleEdge::None,
        ..colored.clone()
    };
    let [sdr, _, pq, hlg] = codings()[..] else {
        unreachable!()
    };
    for (coding, style, codes) in [
        (sdr, &outlined, 1),
        (sdr, &colored, 1),
        (pq, &plain, 1),
        (pq, &colored_plain, 1),
        (hlg, &colored_plain, 1),
        (hlg, &plain, 1),
        (pq, &one_color, 1),
        (hlg, &one_color, 2),
    ] {
        let ten_bit = coding.transfer != Transfer::Sdr;
        let frame = filled(size, ten_bit, || if ten_bit { 300 } else { 60 });
        let mut cpu = frame.clone();
        let paints = raster::text_overlay(
            &showing,
            style,
            &font,
            (size.0 as f32, size.1 as f32),
            Some(&picture),
            &mut Places::default(),
            &text_system,
        );
        let mut tiles = Tiles::new((size.0 as usize, size.1 as usize), coding);
        raster::draw_text(&mut tiles, &paints, &text_system);
        blend::blend(&mut cpu, &tiles.patches());
        let mut gpu = frame.clone();
        let mut layer = Layer::new(size);
        let text = Text {
            showing: Arc::clone(&showing),
            style,
            font: &font,
            picture: &picture,
            places: &mut Places::default(),
            text_system: &text_system,
            fonts: &fonts,
        };
        layer.draw_text(text, &coding);
        layer.blend_into(&mut gpu).unwrap();
        let case = format!("{:?}, {:?}", coding.transfer, style.edge);
        within(&gpu, &cpu, codes).expect(&case);
        let drawn = samples(&cpu)
            .iter()
            .zip(samples(&frame))
            .filter(|(a, b)| **a != *b)
            .count();
        assert!(drawn > 300, "{case}: {drawn} drawn");
    }
    cx.quit();
}
