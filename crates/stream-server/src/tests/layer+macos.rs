use std::cell::RefCell;
use std::collections::HashMap;

use gpui::TestAppContext;
use hegel::TestCase;
use subtitles::Showing;
use subtitles::typeset::{Target, Typeset};

use super::*;
use crate::layer::tests::{
    Case, Words, any_case, blended_on_cpu, bordered, clear, codings, filled, line, odd_whole,
    samples, text_cases, typesetter, within,
};
use crate::overlay::Transfer;

thread_local! {
    /// A layer of each size, its GPU made once for every test on the
    /// thread.
    static LAYERS: RefCell<HashMap<(u32, u32), Layer>> = RefCell::default();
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
    let cpu = blended_on_cpu(frame, images, placement, coding);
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
// Enough cases that some narrow a wide image, a frame's pixel taking more
// than ten of its.
#[hegel::test(test_cases = 300)]
fn any_image_is_blended_within_a_code_of_the_cpus_blend(tc: TestCase) {
    let Case {
        frame,
        image,
        placement,
        coding,
    } = any_case(&tc);
    let (gpu, cpu) = blended_both_ways(&frame, &[image], placement, &coding);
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
    let whole = odd_whole();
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
    let coding = Coding::of(None, 10);
    layer.draw_images(
        Drawn::Set(1),
        &[bordered()],
        ((16, 10), [0.0, 1.0]),
        &coding,
    );
    let drawn = layer.gpu.as_ref().and_then(|gpu| gpu.drawn);
    assert_eq!(drawn, Some([5, 2, 10, 6]));
}

/// An image all of whose pixels are clear shows, but nothing's blended in:
/// no pass is run.
#[test]
fn a_layer_drawn_clear_blends_nothing() {
    let mut layer = Layer::new((16, 10));
    let coding = Coding::of(None, 10);
    layer.draw_images(Drawn::Set(1), &[clear()], ((16, 10), [0.0, 1.0]), &coding);
    assert!(layer.shows());
    let frames = Frames::new(Pixel::NV12, (16, 10)).unwrap();
    let buffer = frames.copied(&filled((16, 10), false, || 77)).unwrap();
    assert!(layer.blend(&buffer, false).unwrap().is_none());
}

/// A typeset that can't render on the GPU.
struct Unrendered;

impl Typeset for Unrendered {
    fn draw(&mut self, _: &Showing, _: &mut dyn Target) {}

    fn render(&mut self, _: &Showing, _: (u32, u32)) -> Result<&metal::TextureRef, String> {
        Err("there's no GPU".to_owned())
    }
}

/// Text that can't be rendered isn't drawn: what showed before shows no
/// more, and nothing's blended into frames.
#[test]
fn text_that_cant_be_rendered_shows_nothing() {
    let mut layer = Layer::new((16, 10));
    let coding = Coding::of(None, 10);
    let placement = ((16, 10), [0.0, 1.0]);
    layer.draw_images(Drawn::Set(1), &[line(0, 2)], placement, &coding);
    let frames = Frames::new(Pixel::NV12, (16, 10)).unwrap();
    let buffer = frames.copied(&filled((16, 10), false, || 77)).unwrap();
    assert!(layer.blend(&buffer, false).unwrap().is_some(), "drawn");
    let text = Text {
        showing: Words::new((16, 10)).showing,
        typeset: &mut Unrendered,
    };
    layer.draw_text(text, &coding);
    assert!(!layer.shows());
    assert!(layer.blend(&buffer, false).unwrap().is_none());
}

/// Text rendered on the GPU by the typesetter is blended in within a code
/// or two of what it draws on the CPU (`text_cases`).
#[test]
fn text_is_blended_within_a_code_of_the_cpus() {
    let cx = TestAppContext::with_native_text();
    let typesetter = typesetter(&cx, "Helvetica");
    let size = (320, 180);
    let words = Words::new(size);
    for (coding, style, codes) in text_cases() {
        let ten_bit = coding.transfer != Transfer::Sdr;
        let frame = filled(size, ten_bit, || if ten_bit { 300 } else { 60 });
        let mut typeset = words.typeset(&*typesetter, &style);
        let cpu = words.blended_on_cpu(&frame, &mut *typeset, coding);
        let mut gpu = frame.clone();
        let mut layer = Layer::new(size);
        let text = Text {
            showing: Arc::clone(&words.showing),
            typeset: &mut *typeset,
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
