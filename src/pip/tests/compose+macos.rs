use std::slice;

use core_video::pixel_buffer::{
    kCVPixelFormatType_32BGRA, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
    kCVPixelFormatType_420YpCbCr10BiPlanarFullRange,
    kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange,
};
use hegel::TestCase;
use hegel::generators as gs;
use metal::{Device, MTLRegion};

use super::*;
use crate::media::hdr::{self, REFERENCE_WHITE_NITS};
use crate::media::picture::apply_gamma;
use crate::pip::os::Buffers;
use crate::settings::GAMMA_RANGE;

/// A sample of a Y'CbCr plane, as its container holds it.
pub(in crate::pip) trait Sample: Copy {
    fn code(self) -> u32;
    fn from_code(code: u32) -> Self;
}

impl Sample for u8 {
    fn code(self) -> u32 {
        self.into()
    }

    fn from_code(code: u32) -> Self {
        code.min(255) as u8
    }
}

impl Sample for u16 {
    fn code(self) -> u32 {
        self.into()
    }

    fn from_code(code: u32) -> Self {
        code.min(65535) as u16
    }
}

/// A signal's code, as the pass writes it: in its container, shifted up.
pub(in crate::pip) fn write(ycc: &Ycc, value: f32, (offset, scale): (f32, f32)) -> u32 {
    let code = (offset + value * scale)
        .round()
        .clamp(0.0, ycc.max() as f32);
    (code as u32) << ycc.shift
}

/// A code's signal, as the pass reads it.
pub(in crate::pip) fn read(ycc: &Ycc, code: u32, (offset, scale): (f32, f32)) -> f32 {
    ((code >> ycc.shift) as f32 - offset) / scale
}

pub(in crate::pip) fn luma(ycc: &Ycc, [r, g, b]: [f32; 3]) -> f32 {
    ycc.kr * r + (1.0 - ycc.kr - ycc.kb) * g + ycc.kb * b
}

pub(in crate::pip) fn chroma(ycc: &Ycc, rgb: [f32; 3]) -> [f32; 2] {
    let y = luma(ycc, rgb);
    let [r, _, b] = rgb;
    [
        (b - y) / (2.0 * (1.0 - ycc.kb)),
        (r - y) / (2.0 * (1.0 - ycc.kr)),
    ]
}

fn rgb(ycc: &Ycc, y: f32, [cb, cr]: [f32; 2]) -> [f32; 3] {
    let r = y + 2.0 * (1.0 - ycc.kr) * cr;
    let b = y + 2.0 * (1.0 - ycc.kb) * cb;
    let g = (y - ycc.kr * r - ycc.kb * b) / (1.0 - ycc.kr - ycc.kb);
    [r, g, b]
}

/// `signal` (R', G' or B') with `gamma`, as the block's shader bends it.
pub(in crate::pip) fn bend(signal: f32, gamma: f32, transfer: Option<Transfer>) -> f32 {
    let signal = signal.clamp(0.0, 1.0);
    let bent = |light: f32| hdr::srgb_decode(apply_gamma(hdr::srgb_encode(light), gamma));
    match transfer {
        None => apply_gamma(signal, gamma),
        Some(Transfer::Pq) => {
            let light = hdr::pq_to_nits(signal) / REFERENCE_WHITE_NITS;
            hdr::nits_to_pq(bent(light) * REFERENCE_WHITE_NITS)
        }
        Some(Transfer::Hlg) => {
            let [nits, ..] = hdr::hlg_scene_to_nits([hdr::hlg_to_scene(signal); 3]);
            let light = bent(nits / REFERENCE_WHITE_NITS) * REFERENCE_WHITE_NITS;
            let [scene, ..] = hdr::hlg_nits_to_scene([light; 3]);
            hdr::scene_to_hlg(scene)
        }
    }
}

/// A frame's samples, as codes in their containers: luma by pixel, and
/// chroma pairs by sample, each row by row.
#[derive(Clone, Debug, PartialEq)]
struct Planes {
    width: usize,
    height: usize,
    luma: Vec<u32>,
    chroma: Vec<[u32; 2]>,
}

impl Planes {
    fn chroma_width(&self) -> usize {
        self.width.div_ceil(2)
    }

    /// As `orientation` shows them: each plane mirrored left to right if
    /// it's mirrored, then turned a quarter clockwise as many times as it
    /// turns.
    fn oriented(&self, orientation: Orientation) -> Self {
        /// `samples`, `width` wide, so; and how wide they are then.
        fn plane<T: Copy>(
            samples: &[T],
            width: usize,
            orientation: Orientation,
        ) -> (Vec<T>, usize) {
            let mut samples = samples.to_vec();
            let mut width = width;
            if orientation.is_mirrored() {
                for row in samples.chunks_mut(width) {
                    row.reverse();
                }
            }
            for _ in 0..orientation.clockwise_turns() {
                // A quarter turn clockwise: the left column, bottom up, is
                // the top row.
                let height = samples.len() / width;
                let turned = (0..width)
                    .flat_map(|x| (0..height).rev().map(move |y| (x, y)))
                    .map(|(x, y)| samples[y * width + x])
                    .collect();
                samples = turned;
                width = height;
            }
            (samples, width)
        }
        let (luma, width) = plane(&self.luma, self.width, orientation);
        let (chroma, _) = plane(&self.chroma, self.chroma_width(), orientation);
        Self {
            width,
            height: self.luma.len() / width,
            luma,
            chroma,
        }
    }

    /// A buffer of `format` with these samples, tagged with `transfer`.
    fn buffer(&self, buffers: &mut Buffers, format: u32) -> CVPixelBuffer {
        let buffer = buffers.get(format, self.width, self.height).unwrap();
        let wide = Layout::of_format(format) == Some(true);
        // SAFETY: locked while its planes are written, within their strides.
        unsafe {
            assert_eq!(buffer.lock_base_address(0), 0);
            for (plane, samples) in [
                (0, self.luma.clone()),
                (1, self.chroma.iter().flatten().copied().collect()),
            ] {
                let across = if plane == 0 {
                    self.width
                } else {
                    self.chroma_width() * 2
                };
                let base = buffer.get_base_address_of_plane(plane).cast::<u8>();
                let stride = buffer.get_bytes_per_row_of_plane(plane);
                for (y, row) in samples.chunks(across).enumerate() {
                    let start = base.add(y * stride);
                    if wide {
                        let row_out = slice::from_raw_parts_mut(start.cast::<u16>(), across);
                        for (out, &code) in row_out.iter_mut().zip(row) {
                            *out = u16::from_code(code);
                        }
                    } else {
                        let row_out = slice::from_raw_parts_mut(start, across);
                        for (out, &code) in row_out.iter_mut().zip(row) {
                            *out = u8::from_code(code);
                        }
                    }
                }
            }
            buffer.unlock_base_address(0);
        }
        buffer
    }

    /// The samples of `buffer`, of `format`.
    fn of(buffer: &CVPixelBuffer, format: u32) -> Self {
        let (width, height) = (buffer.get_width(), buffer.get_height());
        let wide = Layout::of_format(format) == Some(true);
        let mut planes = Self {
            width,
            height,
            luma: Vec::new(),
            chroma: Vec::new(),
        };
        // SAFETY: locked while its planes are read, within their strides.
        unsafe {
            assert_eq!(buffer.lock_base_address(0), 0);
            for plane in 0..2 {
                let across = if plane == 0 {
                    width
                } else {
                    width.div_ceil(2) * 2
                };
                let base = buffer.get_base_address_of_plane(plane).cast::<u8>();
                let stride = buffer.get_bytes_per_row_of_plane(plane);
                let mut codes = Vec::new();
                for y in 0..buffer.get_height_of_plane(plane) {
                    let start = base.add(y * stride);
                    if wide {
                        let row = slice::from_raw_parts(start.cast::<u16>(), across);
                        codes.extend(row.iter().map(|&sample| sample.code()));
                    } else {
                        let row = slice::from_raw_parts(start, across);
                        codes.extend(row.iter().map(|&sample| sample.code()));
                    }
                }
                if plane == 0 {
                    planes.luma = codes;
                } else {
                    planes.chroma = codes.as_chunks::<2>().0.to_vec();
                }
            }
            buffer.unlock_base_address(0);
        }
        planes
    }
}

impl Layout {
    /// Whether `format`'s samples are two bytes each, if it's biplanar.
    fn of_format(format: u32) -> Option<bool> {
        #[allow(non_upper_case_globals)]
        match format {
            kCVPixelFormatType_420YpCbCr8BiPlanarFullRange
            | kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange => Some(false),
            kCVPixelFormatType_420YpCbCr10BiPlanarFullRange
            | kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange => Some(true),
            _ => None,
        }
    }
}

/// How `format`'s samples lie, in BT.2020's matrix or BT.709's.
#[allow(non_upper_case_globals)]
fn layout(format: u32, bt2020: bool) -> Layout {
    let (kr, kb) = if bt2020 { Ycc::BT2020 } else { Ycc::BT709 };
    let full_range = matches!(
        format,
        kCVPixelFormatType_420YpCbCr8BiPlanarFullRange
            | kCVPixelFormatType_420YpCbCr10BiPlanarFullRange
    );
    let ycc = |bits: u32| Ycc {
        kr,
        kb,
        bits,
        full_range,
        shift: if bits > 8 { 16 - bits } else { 0 },
    };
    match Layout::of_format(format) {
        Some(true) => Layout::Planes16(ycc(10)),
        Some(false) => Layout::Planes8(ycc(8)),
        None => Layout::Bgra,
    }
}

thread_local! {
    /// One GPU, its pass compiled once for every test on the thread.
    static GPU: (Device, Composer) = {
        let device = Device::system_default().expect("a GPU");
        let composer = Composer::new(&device).expect("the pass compiles");
        (device, composer)
    };
}

/// Subtitles drawn `width` by `height`, premultiplied extended sRGB, on
/// `device`, in floats rather than the halves gpui draws in.
fn drawn(device: &Device, width: usize, height: usize, pixels: &[[f32; 4]]) -> Texture {
    let descriptor = TextureDescriptor::new();
    descriptor.set_pixel_format(MTLPixelFormat::RGBA32Float);
    descriptor.set_width(width as u64);
    descriptor.set_height(height as u64);
    descriptor.set_storage_mode(MTLStorageMode::Shared);
    descriptor.set_usage(MTLTextureUsage::ShaderRead);
    let texture = device.new_texture(&descriptor);
    texture.replace_region(
        MTLRegion::new_2d(0, 0, width as u64, height as u64),
        0,
        pixels.as_ptr().cast(),
        (width * 16) as u64,
    );
    texture
}

/// What the pass makes of `planes`, upright, on the CPU: each step leaves
/// luma by pixel and chroma by the average of the pixels a sample covers,
/// as codes the next reads.
fn model(
    planes: &Planes,
    ycc: &Ycc,
    unit: f32,
    reshaping: Option<&Reshaping>,
    gamma: f32,
    transfer: Option<Transfer>,
    subtitles: Option<&[[f32; 4]]>,
) -> Planes {
    let (width, height, chroma_width) = (planes.width, planes.height, planes.chroma_width());
    let chroma_height = height.div_ceil(2);
    let (luma_range, chroma_range) = (ycc.luma_range(), ycc.chroma_range());
    let mut made = planes.clone();
    let blocks = (0..chroma_height).flat_map(|y| (0..chroma_width).map(move |x| (x, y)));
    for (cx, cy) in blocks {
        let pixels: Vec<(usize, usize)> = [(0, 0), (1, 0), (0, 1), (1, 1)]
            .iter()
            .map(|(dx, dy)| (2 * cx + dx, 2 * cy + dy))
            .filter(|&(x, y)| x < width && y < height)
            .collect();
        let at = |(x, y): (usize, usize)| y * width + x;
        let mut pair = made.chroma[cy * chroma_width + cx];
        let average = |sum: [f32; 3]| sum.map(|total| total / pixels.len() as f32);
        if let Some(reshaping) = reshaping {
            let mut sum = [0.0; 3];
            for &(x, y) in &pixels {
                let place = |at: usize, pixels: usize, samples: usize| {
                    let last = samples - 1;
                    let place = ((at as f32 + 0.5) * samples as f32 / pixels as f32 - 0.5)
                        .clamp(0.0, last as f32);
                    let low = (place as usize).min(last);
                    (low, (low + 1).min(last), place - low as f32)
                };
                let (left, right, along) = place(x, width, chroma_width);
                let (above, below, down) = place(y, height, chroma_height);
                let sample = |x: usize, y: usize| {
                    planes.chroma[y * chroma_width + x].map(|code| code as f32 * unit)
                };
                let lerp = |a: [f32; 2], b: [f32; 2], t: f32| {
                    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
                };
                let [cb, cr] = lerp(
                    lerp(sample(left, above), sample(right, above), along),
                    lerp(sample(left, below), sample(right, below), along),
                    down,
                );
                let samples = [made.luma[at((x, y))] as f32 * unit, cb, cr];
                let nits = reshaping.lms_signal(samples).map(hdr::pq_to_nits);
                let rgb = reshaping.lms_to_rgb(nits).map(hdr::nits_to_pq);
                made.luma[at((x, y))] = write(ycc, luma(ycc, rgb), luma_range);
                sum = std::array::from_fn(|c| sum[c] + rgb[c]);
            }
            pair = chroma(ycc, average(sum)).map(|value| write(ycc, value, chroma_range));
        }
        if gamma != 1.0 {
            let cbcr = pair.map(|code| read(ycc, code, chroma_range));
            let mut sum = [0.0; 3];
            for &pixel in &pixels {
                let y = read(ycc, made.luma[at(pixel)], luma_range);
                let bent = rgb(ycc, y, cbcr).map(|signal| bend(signal, gamma, transfer));
                made.luma[at(pixel)] = write(ycc, luma(ycc, bent), luma_range);
                sum = std::array::from_fn(|c| sum[c] + bent[c]);
            }
            pair = chroma(ycc, average(sum)).map(|value| write(ycc, value, chroma_range));
        }
        if let Some(subtitles) = subtitles {
            let mut sum = [0.0; 4];
            for &pixel in &pixels {
                let [r, g, b, a] = subtitles[at(pixel)];
                let alpha = a.min(1.0);
                let over = if alpha > 0.0 {
                    let color = [r, g, b].map(|value| (value / a).clamp(0.0, 1.0));
                    let signal = match transfer {
                        None => color,
                        Some(transfer) => hdr::sdr_to_hdr(color, transfer),
                    };
                    let [r, g, b] = signal.map(|value| value * alpha);
                    [r, g, b, alpha]
                } else {
                    [0.0; 4]
                };
                if over[3] > 0.0 {
                    let under = read(ycc, made.luma[at(pixel)], luma_range);
                    let value = luma(ycc, [over[0], over[1], over[2]]) + (1.0 - over[3]) * under;
                    made.luma[at(pixel)] = write(ycc, value, luma_range);
                }
                sum = std::array::from_fn(|c| sum[c] + over[c]);
            }
            let [r, g, b, a] = sum.map(|total| total / pixels.len() as f32);
            if a > 0.0 {
                let [cb, cr] = chroma(ycc, [r, g, b]);
                pair = [(cb, pair[0]), (cr, pair[1])].map(|(value, code)| {
                    let under = read(ycc, code, chroma_range);
                    write(ycc, value + (1.0 - a) * under, chroma_range)
                });
            }
        }
        made.chroma[cy * chroma_width + cx] = pair;
    }
    made
}

/// Every sample of `made` within a code of `expected`'s, as the codes are.
fn within_a_code(made: &Planes, expected: &Planes, ycc: &Ycc) -> Result<(), String> {
    let codes = |planes: &Planes| -> Vec<u32> {
        let chroma = planes.chroma.iter().flatten();
        planes
            .luma
            .iter()
            .chain(chroma)
            .map(|code| code >> ycc.shift)
            .collect()
    };
    let (made_codes, expected_codes) = (codes(made), codes(expected));
    match made_codes
        .iter()
        .zip(&expected_codes)
        .position(|(a, b)| a.abs_diff(*b) > 1)
    {
        None => Ok(()),
        Some(at) => Err(format!(
            "sample {at}: {} for {} ({} luma samples first)",
            made_codes[at],
            expected_codes[at],
            made.luma.len()
        )),
    }
}

#[hegel::test]
fn any_frame_is_made_as_its_steps_make_it_within_a_code(tc: TestCase) {
    let format = tc.draw(gs::sampled_from(vec![
        kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
        kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
        kCVPixelFormatType_420YpCbCr10BiPlanarFullRange,
        kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange,
    ]));
    let wide = Layout::of_format(format) == Some(true);
    let (Layout::Planes8(ycc) | Layout::Planes16(ycc)) = layout(format, tc.draw(gs::booleans()))
    else {
        unreachable!("biplanar")
    };
    let width = tc.draw(gs::integers::<usize>().min_value(1).max_value(9));
    let height = tc.draw(gs::integers::<usize>().min_value(1).max_value(9));
    let orientation = Orientation::new(
        tc.draw(gs::integers::<i32>().min_value(0).max_value(3)),
        tc.draw(gs::booleans()),
    );
    let codes = |count: usize| {
        let code = gs::integers::<u32>().max_value(ycc.max());
        let codes = tc.draw(gs::vecs(code).min_size(count).max_size(count));
        codes
            .into_iter()
            .map(|code| code << ycc.shift)
            .collect::<Vec<_>>()
    };
    let chroma_count = width.div_ceil(2) * height.div_ceil(2);
    let planes = Planes {
        width,
        height,
        luma: codes(width * height),
        chroma: codes(chroma_count * 2).as_chunks::<2>().0.to_vec(),
    };
    // Dolby Vision is ten bits, and tagged PQ.
    let reshaping = (wide && tc.draw(gs::booleans())).then(::hdr::testing::reshaping);
    let transfer = match reshaping {
        Some(_) => Some(Transfer::Pq),
        None => tc.draw(gs::sampled_from(vec![
            None,
            Some(Transfer::Pq),
            Some(Transfer::Hlg),
        ])),
    };
    let gamma = match tc.draw(gs::booleans()) {
        true => 1.0,
        false => tc.draw(
            gs::floats::<f32>()
                .min_value(*GAMMA_RANGE.start())
                .max_value(*GAMMA_RANGE.end()),
        ),
    };
    let subtitles = tc.draw(gs::booleans()).then(|| {
        (0..width * height)
            .map(|_| {
                let a: f32 = tc.draw(gs::sampled_from(vec![0.0, 0.25, 0.5, 1.0]));
                let color = || gs::floats::<f32>().min_value(0.0).max_value(1.0);
                let [r, g, b] = [(); 3].map(|_| tc.draw(color()) * a);
                [r, g, b, a]
            })
            .collect::<Vec<_>>()
    });
    let unit = if wide { 1.0 / 65536.0 } else { 1.0 / 256.0 };
    let made_layout = if wide {
        Layout::Planes16(ycc)
    } else {
        Layout::Planes8(ycc)
    };
    // The frame as it shows, which the subtitles are drawn over.
    let shown = planes.oriented(orientation);
    let make = |planes: &Planes, steps: (Option<&Reshaping>, f32, bool), orientation| {
        GPU.with(|(device, composer)| {
            let mut buffers = (Buffers::default(), Buffers::default());
            let from = planes.buffer(&mut buffers.0, format);
            let into = (buffers.1).get(format, shown.width, shown.height).unwrap();
            let drawn = subtitles
                .as_ref()
                .filter(|_| steps.2)
                .map(|pixels| drawn(device, shown.width, shown.height, pixels));
            let work = Work {
                reshaping: steps.0,
                gamma: steps.1,
                transfer,
                subtitles: drawn.as_deref(),
                orientation,
            };
            composer.compose(&from, &into, made_layout, &work).unwrap();
            Planes::of(&into, format)
        })
    };
    let made = make(
        &planes,
        (reshaping.as_ref(), gamma, subtitles.is_some()),
        orientation,
    );
    // Each step on its own, from the frame turned as it shows and then
    // from what the one before made: within a code of what it makes on the
    // CPU, where a code's difference may grow through the next step's
    // curve.
    let steps = [
        (reshaping.is_some(), (reshaping.as_ref(), 1.0, false)),
        (gamma != 1.0, (None, gamma, false)),
        (subtitles.is_some(), (None, 1.0, true)),
    ];
    let mut stepped = shown.clone();
    for (_, step) in steps.into_iter().filter(|(done, _)| *done) {
        let (reshaping, gamma, laid) = step;
        let laid_over = subtitles.as_deref().filter(|_| laid);
        let expected = model(&stepped, &ycc, unit, reshaping, gamma, transfer, laid_over);
        stepped = make(&stepped, step, Orientation::UPRIGHT);
        if let Err(why) = within_a_code(&stepped, &expected, &ycc) {
            panic!(
                "{format:#x} {width} × {height}, {ycc:?}, reshaped {}, gamma {gamma}, \
                 {transfer:?}, subtitles {laid}: {why}",
                reshaping.is_some()
            );
        }
    }
    assert_eq!(
        made, stepped,
        "all at once and {orientation:?}, as turned first and one after another"
    );
}

#[test]
fn a_blue_at_bt2020s_edge_is_reshaped_as_on_the_cpu() {
    // Its green is what's left of its light's thousands of nits taken
    // from each other: PQ's light as ST 2084 writes it was a few bits out
    // in f32, which put the GPU's luma 14 codes from the CPU's.
    let format = kCVPixelFormatType_420YpCbCr10BiPlanarFullRange;
    let Layout::Planes16(ycc) = layout(format, false) else {
        unreachable!("biplanar")
    };
    let planes = Planes {
        width: 2,
        height: 2,
        luma: vec![960 << 6; 4],
        chroma: vec![[309 << 6, 195 << 6]],
    };
    let reshaping = ::hdr::testing::reshaping();
    let made = GPU.with(|(_, composer)| {
        let mut buffers = (Buffers::default(), Buffers::default());
        let from = planes.buffer(&mut buffers.0, format);
        let into = buffers.1.get(format, 2, 2).unwrap();
        let work = Work {
            reshaping: Some(&reshaping),
            gamma: 1.0,
            transfer: Some(Transfer::Pq),
            subtitles: None,
            orientation: Orientation::UPRIGHT,
        };
        composer
            .compose(&from, &into, Layout::Planes16(ycc), &work)
            .unwrap();
        Planes::of(&into, format)
    });
    let unit = 1.0 / 65536.0;
    let model = model(
        &planes,
        &ycc,
        unit,
        Some(&reshaping),
        1.0,
        Some(Transfer::Pq),
        None,
    );
    within_a_code(&made, &model, &ycc).unwrap();
}

#[test]
fn a_frame_turns_each_plane_as_it_shows() {
    // 3 × 2, every sample its own: turned a quarter clockwise, 2 × 3.
    let format = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
    let planes = Planes {
        width: 3,
        height: 2,
        luma: (20..26).collect(),
        chroma: vec![[100, 101], [110, 111]],
    };
    let made = GPU.with(|(_, composer)| {
        let mut buffers = (Buffers::default(), Buffers::default());
        let from = planes.buffer(&mut buffers.0, format);
        let into = buffers.1.get(format, 2, 3).unwrap();
        let work = Work {
            reshaping: None,
            gamma: 1.0,
            transfer: None,
            subtitles: None,
            orientation: Orientation::new(1, false),
        };
        composer
            .compose(&from, &into, layout(format, false), &work)
            .unwrap();
        Planes::of(&into, format)
    });
    // The left column, bottom up, is the top row.
    assert_eq!(made.luma, [23, 20, 24, 21, 25, 22]);
    // A chroma plane of one column, 1 × 2, turns into a row.
    assert_eq!(made.chroma, [[100, 101], [110, 111]]);
}

#[test]
fn codes_are_rounded_to_the_nearest() {
    let format = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
    let planes = Planes {
        width: 2,
        height: 2,
        luma: vec![16; 4],
        chroma: vec![[128, 128]],
    };
    // Opaque grey a quarter of the way to white: 16 + 219 / 4 = 70.75.
    let grey = [[0.25, 0.25, 0.25, 1.0]; 4];
    let made = GPU.with(|(device, composer)| {
        let mut buffers = (Buffers::default(), Buffers::default());
        let from = planes.buffer(&mut buffers.0, format);
        let into = buffers.1.get(format, 2, 2).unwrap();
        let drawn = drawn(device, 2, 2, &grey);
        let work = Work {
            reshaping: None,
            gamma: 1.0,
            transfer: None,
            subtitles: Some(&drawn),
            orientation: Orientation::UPRIGHT,
        };
        composer
            .compose(&from, &into, layout(format, false), &work)
            .unwrap();
        Planes::of(&into, format)
    });
    assert_eq!(made.luma, [71; 4]);
    assert_eq!(made.chroma, [[128, 128]]);
}

#[test]
fn a_frame_is_made_only_as_big_as_its_source_turned() {
    let format = kCVPixelFormatType_32BGRA;
    GPU.with(|(_, composer)| {
        let mut buffers = (Buffers::default(), Buffers::default());
        let from = buffers.0.get(format, 4, 2).unwrap();
        let into = buffers.1.get(format, 4, 2).unwrap();
        let work = Work {
            reshaping: None,
            gamma: 1.0,
            transfer: None,
            subtitles: None,
            orientation: Orientation::new(1, false),
        };
        assert!(composer.compose(&from, &into, Layout::Bgra, &work).is_err());
    });
}

#[test]
fn bgra_is_bent_and_laid_over_channel_by_channel() {
    let format = kCVPixelFormatType_32BGRA;
    let (width, height) = (3, 2);
    // Half covered by half-transparent white, half by nothing.
    let subtitles: Vec<[f32; 4]> = (0..width * height)
        .map(|at| if at % 2 == 0 { [0.5; 4] } else { [0.0; 4] })
        .collect();
    let gamma = 1.7;
    let made = GPU.with(|(device, composer)| {
        let mut buffers = (Buffers::default(), Buffers::default());
        let from = buffers.0.get(format, width, height).unwrap();
        // SAFETY: locked while its rows are written, within its stride.
        unsafe {
            assert_eq!(from.lock_base_address(0), 0);
            let base = from.get_base_address().cast::<u8>();
            for y in 0..height {
                let row = slice::from_raw_parts_mut(base.add(y * from.get_bytes_per_row()), 12);
                row.copy_from_slice(&[64, 128, 200, 255].repeat(width));
            }
            from.unlock_base_address(0);
        }
        let into = buffers.1.get(format, width, height).unwrap();
        let drawn = drawn(device, width, height, &subtitles);
        let work = Work {
            reshaping: None,
            gamma,
            transfer: None,
            subtitles: Some(&drawn),
            orientation: Orientation::UPRIGHT,
        };
        composer.compose(&from, &into, Layout::Bgra, &work).unwrap();
        let mut pixels = Vec::new();
        // SAFETY: locked while its rows are read, within its stride.
        unsafe {
            assert_eq!(into.lock_base_address(0), 0);
            let base = into.get_base_address().cast::<u8>();
            for y in 0..height {
                let row = slice::from_raw_parts(base.add(y * into.get_bytes_per_row()), 12);
                pixels.extend_from_slice(row.as_chunks::<4>().0);
            }
            into.unlock_base_address(0);
        }
        pixels
    });
    let bent =
        [64u8, 128, 200].map(|code| (apply_gamma(f32::from(code) / 255.0, gamma) * 255.0).round());
    for (at, pixel) in made.iter().enumerate() {
        let expected = if at % 2 == 0 {
            bent.map(|code| ((0.5 + 0.5 * code / 255.0) * 255.0).round())
        } else {
            bent
        };
        let expected = [expected[0], expected[1], expected[2], 255.0].map(|code| code as u8);
        assert!(
            pixel.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1),
            "{pixel:?} for {expected:?} at {at}"
        );
    }
}

/// The frames' shader takes HDR's light and Dolby Vision's reshaping from
/// the hdr crate's prelude, which it's compiled after, and writes none of
/// it again.
#[test]
fn takes_hdrs_light_and_reshaping_from_the_prelude_alone() {
    let ours = include_str!("../compose.metal");
    let repeated = ::hdr::shaders::repeated(ours, ::hdr::shaders::METAL);
    assert_eq!(repeated, Vec::<&str>::new(), "written again");
    assert!(ours.contains("dovi_light(") && ours.contains("nits_to_pq("));
}
