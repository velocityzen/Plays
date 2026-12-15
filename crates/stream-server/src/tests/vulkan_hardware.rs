use std::cell::RefCell;
use std::collections::HashMap;
use std::os::fd::AsFd as _;
use std::sync::OnceLock;

use ffmpeg::format::Pixel;
use ffmpeg::frame;
use ffmpeg_next as ffmpeg;
use gpui::{TestAppContext, WindowTextSystem};
use hegel::TestCase;
use subtitles::render::Places;

use super::*;
use crate::layer::tests::{
    Case, Words, any_case, blended_on_cpu, bordered, clear, codings, filled, line, odd_whole,
    samples, text_cases, within,
};

thread_local! {
    /// A GPU for each size of frame, made once for every test on the
    /// thread.
    static GPUS: RefCell<HashMap<(u32, u32), Gpu>> = RefCell::default();
}

/// Whether there's a GPU here that imports DMA-BUFs' images, as these
/// tests need: lavapipe, `VK_DRIVER_FILES` naming it, where there's a
/// `/dev/udmabuf`.
fn imports_here() -> bool {
    static HERE: OnceLock<bool> = OnceLock::new();
    let here = *HERE.get_or_init(|| Gpu::new((16, 10)).is_ok_and(|gpu| gpu.imports_planes()));
    if !here {
        skipped::skip(
            skipped::Need::Gpu,
            "no GPU here that imports DMA-BUFs' images",
        );
    }
    here
}

/// The GPU, for frames `size` big, which imports frames' planes.
fn new_gpu(size: (u32, u32)) -> Gpu {
    Gpu::new(size).expect("a GPU, as there was one to check it imports")
}

/// With the GPU for frames `size` big.
fn with_gpu<T>(size: (u32, u32), then: impl FnOnce(&mut Gpu) -> T) -> T {
    GPUS.with_borrow_mut(|gpus| then(gpus.entry(size).or_insert_with(|| new_gpu(size))))
}

/// A frame in a DMA-BUF exported from Vulkan, as a decoder hands one over:
/// both its planes in one buffer, chroma's rows after luma's, as wide.
struct Exported {
    context: Arc<gpu::Context>,
    texture: gpu::Texture,
    export: gpu::DmaBufExport,
    size: (u32, u32),
    ten_bit: bool,
}

impl Exported {
    /// `frame`, NV12 or P010, in a DMA-BUF of `context`'s, handed over.
    fn new(context: &Arc<gpu::Context>, frame: &frame::Video) -> Self {
        let size = (frame.width(), frame.height());
        let ten_bit = frame.format() == Pixel::P010LE;
        let (texture, export) = context
            .export_dma_buf(&gpu::DmaBufTextureDesc {
                name: "frame",
                format: if ten_bit {
                    gpu::TextureFormat::R16Uint
                } else {
                    gpu::TextureFormat::R8Uint
                },
                size: extent(size),
                usage: gpu::TextureUsage::COPY,
            })
            .expect("a frame exported");
        let exported = Self {
            context: Arc::clone(context),
            texture,
            export,
            size,
            ten_bit,
        };
        let mut rows = exported.rows(frame);
        exported.copy(&mut rows, true);
        exported
    }

    /// Its planes, as the layer's blended into them.
    fn planes(&self) -> Planes<'_> {
        let luma = self.export.plane;
        let chroma = gpu::DmaBufPlane {
            offset: luma.offset + luma.pitch * u64::from(self.size.1),
            ..luma
        };
        let fd = self.export.fd.as_fd();
        Planes {
            size: self.size,
            ten_bit: self.ten_bit,
            planes: [Plane { fd, layout: luma }, Plane { fd, layout: chroma }],
        }
    }

    /// It, taken back, as a frame.
    fn frame(&self) -> frame::Video {
        let mut rows = vec![0; self.row_bytes() * extent(self.size).height as usize];
        self.copy(&mut rows, false);
        let mut frame = filled(self.size, self.ten_bit, || 0);
        let (width, height) = (self.size.0 as usize, self.size.1 as usize);
        let mut rows = rows.chunks(self.row_bytes());
        for (plane, (across, down)) in
            [(width, height), (width.div_ceil(2) * 2, height.div_ceil(2))]
                .into_iter()
                .enumerate()
        {
            let bytes = across * self.sample_bytes();
            let (data, stride) = ffmpeg_safe::plane_mut(&mut frame, plane).unwrap();
            for (to, from) in data.chunks_mut(stride).zip(rows.by_ref().take(down)) {
                to[..bytes].copy_from_slice(&from[..bytes]);
            }
        }
        frame
    }

    /// `frame`'s rows, as its texture holds them: luma's, then chroma's,
    /// each padded to a row of the texture.
    fn rows(&self, frame: &frame::Video) -> Vec<u8> {
        let (width, height) = (self.size.0 as usize, self.size.1 as usize);
        let mut rows = Vec::new();
        for (plane, (across, down)) in
            [(width, height), (width.div_ceil(2) * 2, height.div_ceil(2))]
                .into_iter()
                .enumerate()
        {
            let (data, stride) = ffmpeg_safe::plane(frame, plane).unwrap();
            for row in data.chunks(stride).take(down) {
                let start = rows.len();
                rows.extend_from_slice(&row[..across * self.sample_bytes()]);
                rows.resize(start + self.row_bytes(), 0);
            }
        }
        rows
    }

    fn sample_bytes(&self) -> usize {
        if self.ten_bit { 2 } else { 1 }
    }

    fn row_bytes(&self) -> usize {
        extent(self.size).width as usize * self.sample_bytes()
    }

    /// Copy `rows` into its texture, the first time, which is then handed
    /// over, if `into`; else take it back, and copy it out into them.
    fn copy(&self, rows: &mut [u8], into: bool) {
        let context = &self.context;
        let buffer = context.create_buffer(gpu::BufferDesc {
            name: "frame's rows",
            size: rows.len() as u64,
            memory: gpu::Memory::Shared,
        });
        let mut encoder = context.create_command_encoder(gpu::CommandEncoderDesc {
            name: "frame",
            buffer_count: 1,
        });
        encoder.start();
        let bytes_per_row = self.row_bytes() as u32;
        if into {
            // SAFETY: the buffer is mapped, as long as `rows`, and new.
            unsafe { std::ptr::copy_nonoverlapping(rows.as_ptr(), buffer.data(), rows.len()) };
            encoder.init_texture(self.texture);
            encoder.transfer("frame in").copy_buffer_to_texture(
                buffer.into(),
                bytes_per_row,
                self.texture.into(),
                extent(self.size),
            );
            encoder.release_dma_buf(self.texture);
        } else {
            encoder.acquire_dma_buf(self.texture);
            encoder.transfer("frame out").copy_texture_to_buffer(
                self.texture.into(),
                buffer.into(),
                bytes_per_row,
                extent(self.size),
            );
        }
        let copied = context.submit(&mut encoder);
        assert!(context.wait_for(&copied, !0), "the frame was copied");
        if !into {
            // SAFETY: the buffer is mapped, as long as `rows`, and the copy
            // into it done.
            unsafe { std::ptr::copy_nonoverlapping(buffer.data(), rows.as_mut_ptr(), rows.len()) };
        }
        context.destroy_command_encoder(&mut encoder);
        context.destroy_buffer(buffer);
    }
}

impl Drop for Exported {
    fn drop(&mut self) {
        self.context.destroy_texture(self.texture);
    }
}

/// The texture a frame `size` big is exported in: as wide as its chroma's
/// rows, and as tall as both planes' rows.
fn extent((width, height): (u32, u32)) -> gpu::Extent {
    gpu::Extent {
        width: width.div_ceil(2) * 2,
        height: height + height.div_ceil(2),
        depth: 1,
    }
}

/// `frame`, exported, with what `gpu` has drawn blended into it, taken
/// back.
fn blended(gpu: &mut Gpu, frame: &frame::Video) -> frame::Video {
    let exported = Exported::new(gpu.context(), frame);
    if let Some(blend) = gpu.blend(&exported.planes()).unwrap() {
        blend.done().unwrap();
    }
    exported.frame()
}

/// `images` blended into `frame` as the GPU blends them into its planes,
/// imported, and as the CPU does.
fn blended_both_ways(
    frame: &frame::Video,
    images: &[Image],
    placement: ((u32, u32), [f64; 2]),
    coding: &Coding,
) -> (frame::Video, frame::Video) {
    let cpu = blended_on_cpu(frame, images, placement, coding);
    let gpu = with_gpu((frame.width(), frame.height()), |gpu| {
        gpu.images(images, placement, coding).unwrap();
        blended(gpu, frame)
    });
    (gpu, cpu)
}

/// A frame goes out of a DMA-BUF and back as it was, with nothing blended
/// in.
#[test]
fn a_frame_is_exported_and_taken_back_as_it_was() {
    if !imports_here() {
        return;
    }
    for ten_bit in [false, true] {
        let mut next = 0u16;
        let frame = filled((17, 11), ten_bit, || {
            next = (next + 37) % 1000;
            if ten_bit { next } else { next % 256 }
        });
        let back = with_gpu((17, 11), |gpu| Exported::new(gpu.context(), &frame).frame());
        assert_eq!(samples(&back), samples(&frame), "ten bits: {ten_bit}");
    }
}

/// Whatever a display set's image, its palette and where its canvas goes,
/// the GPU scales and blends it into any frame's planes within a code of
/// the CPU.
// Enough cases that some narrow a wide image, a frame's pixel taking more
// than ten of its.
#[hegel::test(test_cases = 300)]
fn any_image_is_blended_within_a_code_of_the_cpus_blend(tc: TestCase) {
    if !imports_here() {
        return;
    }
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
    if !imports_here() {
        return;
    }
    let placement = ((48, 26), [0.0, 1.0]);
    let luma = |frame: &frame::Video| samples(frame)[..48 * 26].to_vec();
    for ten_bit in [false, true] {
        let frame = filled((48, 26), ten_bit, || if ten_bit { 400 } else { 100 });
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
}

/// A frame of an odd size is blended into to its last row and column,
/// whose chroma samples cover a pixel or two.
#[test]
fn odd_frames_are_blended_into_to_their_edges() {
    if !imports_here() {
        return;
    }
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

/// What's drawn is bounded by its drawn pixels, which alone are blended
/// into frames: an image's, but for its clear border.
#[test]
fn the_gpu_finds_the_bounds_of_whats_drawn() {
    if !imports_here() {
        return;
    }
    let coding = Coding::of(None, 10);
    let placement = ((16, 10), [0.0, 1.0]);
    with_gpu((16, 10), |gpu| {
        gpu.images(&[bordered()], placement, &coding).unwrap();
        assert_eq!(gpu.drawn, Some([5, 2, 10, 6]));
        let frame = filled((16, 10), false, || 77);
        let drawn = blended(gpu, &frame);
        let changed: Vec<_> = samples(&drawn)[..16 * 10]
            .iter()
            .zip(samples(&frame))
            .enumerate()
            .filter(|(_, (a, b))| **a != *b)
            .map(|(at, _)| (at % 16, at / 16))
            .collect();
        assert!(!changed.is_empty());
        assert!(
            changed
                .iter()
                .all(|&(x, y)| (5..10).contains(&x) && (2..6).contains(&y)),
            "{changed:?}"
        );
    });
}

/// Nothing's blended in while nothing's drawn: neither before anything is,
/// nor once an image all of whose pixels are clear is.
#[test]
fn nothing_drawn_blends_nothing() {
    if !imports_here() {
        return;
    }
    let mut gpu = new_gpu((16, 10));
    let frame = filled((16, 10), false, || 77);
    let exported = Exported::new(gpu.context(), &frame);
    assert!(gpu.blend(&exported.planes()).unwrap().is_none());
    let coding = Coding::of(None, 10);
    gpu.images(&[clear()], ((16, 10), [0.0, 1.0]), &coding)
        .unwrap();
    assert_eq!(gpu.drawn, None);
    assert!(gpu.blend(&exported.planes()).unwrap().is_none());
    assert_eq!(samples(&exported.frame()), samples(&frame));
}

/// A frame of another size than the layer's isn't blended into, nor planes
/// that aren't in their DMA-BUF.
#[test]
fn planes_that_dont_fit_are_an_error() {
    if !imports_here() {
        return;
    }
    let coding = Coding::of(None, 10);
    with_gpu((16, 10), |gpu| {
        gpu.images(&[bordered()], ((16, 10), [0.0, 1.0]), &coding)
            .unwrap();
        let other = Exported::new(gpu.context(), &filled((30, 64), false, || 77));
        let err = gpu.blend(&other.planes()).err().unwrap();
        assert!(err.contains("(30, 64)"), "{err}");
        let frame = Exported::new(gpu.context(), &filled((16, 10), false, || 77));
        let mut planes = frame.planes();
        planes.planes[1].layout.offset += 1 << 30;
        let err = gpu.blend(&planes).err().unwrap();
        assert!(err.contains("wasn't imported"), "{err}");
    });
}

/// Text drawn by gpui's renderer is blended into a frame's planes within a
/// code or two of the CPU's raster (`text_cases`).
#[test]
fn text_is_blended_within_a_code_of_the_cpus() {
    if !imports_here() {
        return;
    }
    let cx = TestAppContext::with_native_text();
    let fonts = cx.update(|cx| cx.text_system().clone());
    let text_system = WindowTextSystem::new(Arc::clone(&fonts));
    let size = (320, 180);
    let words = Words::new(size, "DejaVu Sans");
    for (coding, style, codes) in text_cases() {
        let ten_bit = coding.transfer != Transfer::Sdr;
        let frame = filled(size, ten_bit, || if ten_bit { 300 } else { 60 });
        let cpu = words.blended_on_cpu(&frame, &style, &text_system, coding);
        let gpu = with_gpu(size, |gpu| {
            let text = Text {
                showing: Arc::clone(&words.showing),
                style: &style,
                font: &words.font,
                picture: &words.picture,
                places: &mut Places::default(),
                text_system: &text_system,
                fonts: &fonts,
            };
            gpu.text(text, &coding).unwrap();
            blended(gpu, &frame)
        });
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
