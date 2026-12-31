//! The pass against the CPU, on fixtures' pictures: which needs a GPU, and
//! a hardware encoder for the encoder's own choices.

use std::path::PathBuf;

use ffmpeg::format::Pixel;
use ffmpeg::{Packet, Rational, ffi, frame};
use ffmpeg_next as ffmpeg;

use super::os::Failing;
use super::*;
use crate::encode::{Colors, Encoders, Prepared, VideoEncoder, VideoSettings};
use crate::layer::tests::samples;
use crate::layer::{Drawn, Frames};
use crate::overlay::{self, Image};
use crate::profile::VideoCodec;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

/// The first `count` pictures of the fixture `name`, decoded on the GPU if
/// `gpu`, else in software; `None`, said so, where the GPU refused it.
fn pictures(name: &str, gpu: bool, count: usize) -> Option<Vec<frame::Video>> {
    let mut input = ffmpeg_safe::input_file(&fixture(name)).unwrap();
    let stream = input.streams().best(ffmpeg::media::Type::Video).unwrap();
    let (index, parameters, time_base) = (
        stream.index(),
        stream.parameters().clone(),
        stream.time_base(),
    );
    let pool = decoders::pool::Pool::new(decoders::pool::Policy::NONE);
    let setup = decoders::Setup {
        time_base,
        frame_rate: 25.0,
        threads: decoders::Threads::of(&parameters, 1),
        set_up: |_| {},
    };
    let mut decoder = decoders::Decoder::open(&pool, &parameters, gpu, setup).unwrap();
    let mut pictures = Vec::new();
    let take = |decoder: &mut decoders::Decoder, pictures: &mut Vec<frame::Video>| {
        let mut frame = frame::Video::empty();
        while pictures.len() < count && decoder.receive(&mut frame) {
            pictures.push(std::mem::replace(&mut frame, frame::Video::empty()));
        }
    };
    for (stream, packet) in input.packets() {
        if stream.index() == index {
            decoder.send(&packet);
            take(&mut decoder, &mut pictures);
        }
    }
    decoder.send_eof();
    take(&mut decoder, &mut pictures);
    if test_skipped::gpu_refused(decoder.refused()) {
        return None;
    }
    assert_eq!(pictures.len(), count, "{name}'s pictures");
    let on_gpu = pictures.iter().all(decoders::is_hardware_frame);
    assert_eq!(on_gpu, gpu, "{name} decoded on the GPU");
    Some(pictures)
}

/// The first picture of the fixture `name`, decoded on the GPU if `gpu`;
/// `None`, said so, where that refused it.
fn picture(name: &str, gpu: bool) -> Option<frame::Video> {
    Some(pictures(name, gpu, 1)?.remove(0))
}

/// Another reference to `frame`'s picture.
fn another(frame: &frame::Video) -> frame::Video {
    let mut copy = frame::Video::empty();
    // SAFETY: both frames are valid, and the new one is blank.
    assert!(unsafe { ffi::av_frame_ref(copy.as_mut_ptr(), frame.as_ptr()) } >= 0);
    copy
}

/// A hardware encoder of `size`, 10-bit HEVC or 8-bit H.264, tagged with
/// `colors`, else BT.709, reshaping Dolby Vision's IPT if it `reshapes`.
fn encoder(
    size: (u32, u32),
    ten_bit: bool,
    colors: Option<Colors>,
    reshapes: bool,
) -> VideoEncoder {
    crate::init();
    let codec = if ten_bit {
        VideoCodec::Hevc
    } else {
        VideoCodec::H264
    };
    let encoder =
        (Encoders::default().video(codec, size.0, size.1, ten_bit)).expect("a hardware encoder");
    VideoEncoder::open(&VideoSettings {
        encoder,
        codec,
        width: size.0,
        height: size.1,
        ten_bit,
        bit_rate: 1_000_000,
        time_base: Rational::new(1, 25),
        frame_rate: Some(Rational::new(25, 1)),
        colors,
        reshapes,
        global_header: false,
    })
    .expect("the encoder opens")
}

/// HDR10's colors, kept.
fn hdr10() -> Colors {
    Colors {
        primaries: Some(ffi::AVColorPrimaries::AVCOL_PRI_BT2020),
        transfer: Some(ffi::AVColorTransferCharacteristic::AVCOL_TRC_SMPTE2084),
        space: Some(ffi::AVColorSpace::AVCOL_SPC_BT2020_NCL),
    }
}

/// `decoded` converted on the GPU as `encoder` has it converted, with
/// `adjustments` done, where it's `fitted`, and its subtitles' layer
/// blended in if `blended`: read back from the pixel buffer it's made in.
fn on_gpu(
    encoder: &mut VideoEncoder,
    decoded: frame::Video,
    adjustments: Option<&Adjustments>,
    fitted: Option<[u32; 4]>,
    blended: bool,
) -> frame::Video {
    let Prepared::OnGpu(job) = encoder.prepare(decoded, adjustments, fitted).unwrap() else {
        panic!("the GPU doesn't convert it");
    };
    let size = encoder.size();
    let ten_bit = job.convert.kind[3] == 6;
    let format = if ten_bit { Pixel::P010LE } else { Pixel::NV12 };
    let frames = Frames::new(format, size).unwrap();
    let buffer = frames.get().unwrap();
    let pixels;
    let planes = match &job.layout {
        Some(layout) => Planes::Memory(&job.source, layout),
        None => {
            pixels = filters::pixel_buffer(&job.source).unwrap();
            Planes::Buffer(&pixels)
        }
    };
    let layer = encoder.layer();
    let over = layer.shown().filter(|_| blended);
    assert_eq!(over.is_some(), blended, "the subtitles show");
    let mut gpu = Gpu::new().unwrap();
    assert!(over.as_ref().is_none_or(|over| gpu.reads(over)));
    let parameters = (
        &job.convert,
        &job.tone,
        job.dovi.as_slice(),
        job.gamut.as_ref(),
    );
    gpu.start(
        planes,
        &job.described,
        parameters,
        &buffer,
        ten_bit,
        over.as_ref(),
    )
    .unwrap()
    .done()
    .unwrap();
    let mut made = frame::Video::new(format, size.0, size.1);
    frames.read(&buffer, &mut made).unwrap();
    made
}

/// How far apart `made`'s codes are from `expected`'s: on average and at
/// most.
fn apart(made: &frame::Video, expected: &frame::Video) -> (f64, u16) {
    let (average, largest, _) = gaps(made, expected);
    (average, largest)
}

/// How far apart `made`'s codes are from `expected`'s: on average, at
/// most, and the first sample that far apart.
fn gaps(made: &frame::Video, expected: &frame::Video) -> (f64, u16, usize) {
    let (made, expected) = (samples(made), samples(expected));
    assert_eq!(made.len(), expected.len());
    let gaps: Vec<u16> = made
        .iter()
        .zip(&expected)
        .map(|(a, b)| a.abs_diff(*b))
        .collect();
    let sum: f64 = gaps.iter().map(|&gap| f64::from(gap)).sum();
    let largest = gaps.iter().copied().max().unwrap_or(0);
    let at = gaps.iter().position(|&gap| gap == largest).unwrap_or(0);
    (sum / gaps.len() as f64, largest, at)
}

/// Where `samples`' sample `at` of `frame` is: its plane, column and row.
fn sample_at(frame: &frame::Video, at: usize) -> (usize, usize, usize) {
    let (width, height) = (frame.width() as usize, frame.height() as usize);
    if at < width * height {
        return (0, at % width, at / width);
    }
    let across = width.div_ceil(2) * 2;
    let at = at - width * height;
    (1, at % across, at / across)
}

/// Whether `made` is within `mean` codes of `expected` on average, and
/// `most` at most, codes of 8 bits: 10-bit frames four times as many.
fn near(made: &frame::Video, expected: &frame::Video, mean: f64, most: u16) -> Result<(), String> {
    let (average, largest, at) = gaps(made, expected);
    let unit = if made.format() == Pixel::P010LE { 4 } else { 1 };
    if average <= mean * f64::from(unit) && largest <= most * unit {
        Ok(())
    } else {
        let (made_code, expected_code) = (samples(made)[at], samples(expected)[at]);
        Err(format!(
            "{average:.3} codes apart on average, {largest} at most: {made_code}, not \
             {expected_code}, at {:?} (plane, column, row)",
            sample_at(made, at)
        ))
    }
}

/// SDR's only scaled: a picture the size it's encoded at comes out as the
/// CPU makes it, decoded on the GPU or in software; one scaled up within a
/// code or two, the GPU's bilinear filter not quite swscale's.
#[test]
fn scales_sdr_as_the_cpu_does() {
    for gpu in [true, false] {
        let Some(decoded) = picture("clip.mp4", gpu) else {
            continue;
        };
        for (size, mean, most) in [((160, 120), 0.0, 0), ((320, 180), 0.1, 2)] {
            let mut encoder = encoder(size, false, None, false);
            let cpu = encoder.on_cpu(another(&decoded), None, None).unwrap();
            let made = on_gpu(&mut encoder, another(&decoded), None, None, false);
            if let Err(err) = near(&made, &cpu, mean, most) {
                panic!("decoded on the GPU {gpu}, at {size:?}: {err}");
            }
        }
    }
}

/// HDR10 is fitted to SDR as the CPU fits it, within a code, at either
/// depth.
#[test]
fn fits_hdr10_to_sdr_as_the_cpu_does() {
    let decoded = picture("clip-hdr10.mkv", false).unwrap();
    for ten_bit in [false, true] {
        let mut encoder = encoder((160, 120), ten_bit, None, false);
        let cpu = encoder.on_cpu(another(&decoded), None, None).unwrap();
        let made = on_gpu(&mut encoder, another(&decoded), None, None, false);
        if let Err(err) = near(&made, &cpu, 0.1, 1) {
            panic!("10-bit {ten_bit}: {err}");
        }
    }
}

/// HDR10 in other primaries than BT.2020's is fitted from its own as the
/// CPU fits it, within a code.
#[test]
fn fits_hdr10_from_its_own_primaries_as_the_cpu_does() {
    for (primaries, coded) in crate::hdr::tests::REDS {
        let decoded = crate::hdr::tests::red(primaries, coded);
        let mut encoder = encoder((64, 32), true, None, false);
        let cpu = encoder.on_cpu(another(&decoded), None, None).unwrap();
        let made = on_gpu(&mut encoder, another(&decoded), None, None, false);
        if let Err(err) = near(&made, &cpu, 0.5, 1) {
            panic!("{primaries:?}: {err}");
        }
    }
}

/// Dolby Vision's IPT, decoded on the GPU, is reshaped as the CPU reshapes
/// it, within a code: fitted to SDR, or into HDR10 where that's kept. The
/// pass reshapes it as the player does, which is a quarter of a code from
/// the CPU's on average.
#[test]
fn reshapes_dolby_vision_as_the_cpu_does() {
    let Some(decoded) = picture("clip-dv-ipt.mp4", true) else {
        return;
    };
    for (ten_bit, colors) in [(false, None), (true, None), (true, Some(hdr10()))] {
        let mut encoder = encoder((320, 180), ten_bit, colors, true);
        let cpu = encoder.on_cpu(another(&decoded), None, None).unwrap();
        let made = on_gpu(&mut encoder, another(&decoded), None, None, false);
        if let Err(err) = near(&made, &cpu, 0.3, 1) {
            panic!("10-bit {ten_bit}, HDR10 {}: {err}", colors.is_some());
        }
    }
}

/// A picture cropped, turned, mirrored and bent by gamma, fitted in with
/// bars or not, comes out as the CPU makes it, within a few codes where
/// the picture's scaled.
#[test]
fn adjusts_and_fits_a_picture_as_the_cpu_does() {
    let Some(decoded) = picture("clip.mp4", true) else {
        return;
    };
    let cases = [
        (1, true, None, 1.0, Some([70, 0, 180, 180])),
        (0, false, Some(1.0), 1.4, Some([70, 0, 180, 180])),
        (2, true, None, 0.8, None),
        (3, false, Some(16.0 / 9.0), 1.0, None),
    ];
    for (turns, mirrored, crop, gamma, fitted) in cases {
        let adjustments = Adjustments {
            turns,
            mirrored,
            aspect: None,
            crop,
            gamma,
            colors: None,
        };
        let mut encoder = encoder((320, 180), false, None, false);
        let cpu = encoder
            .on_cpu(another(&decoded), Some(&adjustments), fitted)
            .unwrap();
        let made = on_gpu(
            &mut encoder,
            another(&decoded),
            Some(&adjustments),
            fitted,
            false,
        );
        if let Err(err) = near(&made, &cpu, 0.1, 3) {
            panic!("{adjustments:?}, fitted {fitted:?}: {err}");
        }
    }
}

/// A display set's image, drawn into the subtitles' layer, is blended into
/// the picture in the same pass as the CPU's frame has it blended in.
#[test]
fn blends_the_subtitles_in_as_the_cpu_does() {
    let Some(decoded) = picture("clip.mp4", true) else {
        return;
    };
    let size = (160, 120);
    let mut encoder = encoder(size, false, None, false);
    let image = Image {
        x: 20,
        y: 80,
        width: 100,
        height: 24,
        indices: (0..100 * 24).map(|at| (at % 3) as u8).collect(),
        palette: vec![0x0000_0000, 0xFFFF_FFFF, 0x80FF_0000],
    };
    let coding = overlay::Coding::of(None, size.1);
    let layer = encoder.layer();
    layer.draw_images(Drawn::Set(1), &[image], (size, [0.0, 1.0]), &coding);
    assert!(layer.shows());
    let mut cpu = encoder.on_cpu(another(&decoded), None, None).unwrap();
    encoder.layer().blend_into(&mut cpu).unwrap();
    let plain = on_gpu(&mut encoder, another(&decoded), None, None, false);
    assert!(near(&plain, &cpu, 0.5, 6).is_err(), "the subtitles show");
    let made = on_gpu(&mut encoder, another(&decoded), None, None, true);
    if let Err(err) = near(&made, &cpu, 0.01, 1) {
        panic!("{err}");
    }
}

/// A frame the pass can't read, RGB, is made on the CPU, as before.
#[test]
fn a_frame_the_pass_cant_read_is_made_on_the_cpu() {
    let mut encoder = encoder((160, 120), false, None, false);
    let mut rgb = frame::Video::new(Pixel::RGB24, 160, 120);
    let (data, _) = ffmpeg_safe::plane_mut(&mut rgb, 0).unwrap();
    data.fill(200);
    let Prepared::Frame(made) = encoder.prepare(another(&rgb), None, None).unwrap() else {
        panic!("the GPU takes RGB");
    };
    let cpu = encoder.on_cpu(rgb, None, None).unwrap();
    assert_eq!(apart(&made, &cpu), (0.0, 0));
    // The GPU's still had for the frames it reads.
    let Some(decoded) = picture("clip.mp4", true) else {
        return;
    };
    assert!(matches!(
        encoder.prepare(decoded, None, None).unwrap(),
        Prepared::OnGpu(_)
    ));
}

/// Encode `prepared` at `pts`, a keyframe if `key`, and take the packets
/// ready, as a cast does: how many.
fn encode(encoder: &mut VideoEncoder, prepared: Prepared, pts: i64, key: bool) -> usize {
    encoder.encode(prepared, pts, key).unwrap();
    taken(encoder)
}

/// The packets ready taken: how many.
fn taken(encoder: &mut VideoEncoder) -> usize {
    let mut packet = Packet::empty();
    let mut count = 0;
    while encoder.receive(&mut packet) {
        count += 1;
    }
    count
}

/// The packets left once the last frame's sent: how many.
fn last_packets(encoder: &mut VideoEncoder) -> usize {
    encoder.send_eof().unwrap();
    taken(encoder)
}

/// Every frame converted on the GPU is encoded, in turn.
#[test]
fn encodes_every_frame_converted_on_the_gpu() {
    let Some(pictures) = pictures("clip.mp4", true, 10) else {
        return;
    };
    let mut encoder = encoder((160, 120), false, None, false);
    let mut packets = 0;
    for (pts, decoded) in pictures.into_iter().enumerate() {
        let prepared = encoder.prepare(decoded, None, None).unwrap();
        assert!(matches!(prepared, Prepared::OnGpu(_)));
        packets += encode(&mut encoder, prepared, pts as i64, pts == 0);
    }
    assert_eq!(packets + last_packets(&mut encoder), 10);
}

/// A pass that fails, as it starts or once it's run, leaves its frame to
/// the CPU, which is encoded in its turn, and the frames after it too.
#[test]
fn a_pass_that_fails_leaves_its_frame_and_the_rest_to_the_cpu() {
    for failing in [Failing::Start, Failing::Done] {
        let Some(pictures) = pictures("clip.mp4", true, 3) else {
            continue;
        };
        let mut encoder = encoder((160, 120), false, None, false);
        let mut decoded = pictures.into_iter();
        let first = encoder
            .prepare(decoded.next().unwrap(), None, None)
            .unwrap();
        assert!(matches!(first, Prepared::OnGpu(_)));
        encoder.gpu().unwrap().fails = Some(failing);
        let mut packets = encode(&mut encoder, first, 0, true);
        for (pts, picture) in (1..).zip(decoded) {
            let prepared = encoder.prepare(picture, None, None).unwrap();
            // A pass that failed once run is found failed as the next
            // frame's sent.
            let on_gpu = matches!(prepared, Prepared::OnGpu(_));
            assert_eq!(on_gpu, failing == Failing::Done && pts == 1, "{failing:?}");
            packets += encode(&mut encoder, prepared, pts, false);
        }
        assert!(encoder.gpu().is_none(), "{failing:?}: the GPU's off");
        assert_eq!(packets + last_packets(&mut encoder), 3, "{failing:?}");
    }
}

/// HDR10, 64 by 32 and 10 bits in memory, in video range, each plane's
/// samples across its rows `code(plane, x)`.
fn hdr10_picture(code: impl Fn(usize, usize) -> u16) -> frame::Video {
    hdr10_frame(|plane, x, _| code(plane, x))
}

/// HDR10 as `hdr10_picture` makes it, each plane's sample at column `x`
/// and row `y` `code(plane, x, y)`.
fn hdr10_frame(code: impl Fn(usize, usize, usize) -> u16) -> frame::Video {
    let mut picture = frame::Video::new(Pixel::YUV420P10LE, 64, 32);
    picture.set_color_primaries(ffmpeg::color::Primaries::BT2020);
    picture.set_color_transfer_characteristic(ffmpeg::color::TransferCharacteristic::SMPTE2084);
    picture.set_color_space(ffmpeg::color::Space::BT2020NCL);
    picture.set_color_range(ffmpeg::color::Range::MPEG);
    for plane in 0..3 {
        let width = picture.plane_width(plane) as usize;
        let rows = picture.plane_height(plane) as usize;
        let (data, stride) = ffmpeg_safe::plane_mut(&mut picture, plane).unwrap();
        for (y, row) in data.chunks_mut(stride).take(rows).enumerate() {
            for (x, sample) in row[..width * 2]
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .enumerate()
            {
                *sample = code(plane, x, y).to_le_bytes();
            }
        }
    }
    picture
}

/// A Dolby Vision shot of a 1,000-nit master whose trim for 100 nits
/// keeps tone detail of `code`, mastered on a display of `mastering`'s
/// gamut, where it's known.
fn shot(code: u16, mastering: Option<::hdr::Gamut>) -> ::hdr::ShotCurve {
    let trim = ::hdr::Trim {
        tone_detail: code,
        ..::hdr::Trim::new(2081, [2048; 5])
    };
    ::hdr::ShotCurve::new([0, 1229, 3079], [2048; 3], 3079, &[trim]).mastered_in(mastering)
}

/// PQ's 10-bit luma code in video range for `nits`.
fn luma_code(nits: f32) -> u16 {
    (64.0 + ::hdr::nits_to_pq(nits) * 876.0).round() as u16
}

/// The luma code at column `x` of stripes two columns wide, of 150 and
/// 250 nits.
fn stripe(x: usize) -> u16 {
    luma_code(if (x / 2).is_multiple_of(2) {
        150.0
    } else {
        250.0
    })
}

/// HDR10 of `stripe`'s stripes, as `hdr10_picture` makes it, with the
/// shot whose tone detail is `code`.
fn striped_shot(code: u16) -> frame::Video {
    let mut stripes = hdr10_picture(|plane, x| if plane == 0 { stripe(x) } else { 512 });
    assert!(shot(code, None).attach(&mut stripes));
    stripes
}

/// HDR10 of `stripe`'s stripes in rows 8 to 23, bars of `bars` nits above
/// and below, with a shot that keeps all its tone detail, its picture
/// filling `active` of the frame.
fn barred_shot(bars: f32, active: Option<::hdr::ActiveArea>) -> frame::Video {
    let mut barred = hdr10_frame(|plane, x, y| match plane {
        0 if (8..24).contains(&y) => stripe(x),
        0 => luma_code(bars),
        _ => 512,
    });
    assert!(shot(4095, None).filling(active).attach(&mut barred));
    barred
}

/// `frame`'s samples in its rows `rows`, as `samples` gives them: luma's,
/// then chroma's in the rows that cover them.
fn rows_of(frame: &frame::Video, rows: std::ops::Range<usize>) -> Vec<u16> {
    let all = samples(frame);
    let width = frame.width() as usize;
    let luma = width * frame.height() as usize;
    let across = width.div_ceil(2) * 2;
    let chroma = rows.start / 2..rows.end.div_ceil(2);
    [
        &all[rows.start * width..rows.end * width],
        &all[luma + chroma.start * across..luma + chroma.end * across],
    ]
    .concat()
}

/// HDR10 of BT.2020's green, out of BT.709's gamut, as `hdr10_picture`
/// makes it, with a shot mastered on a display of `mastering`'s gamut.
fn green_shot(mastering: Option<::hdr::Gamut>) -> frame::Video {
    let (kr, kb) = (0.2627, 0.0593);
    let [r, g, b] = [5.0, 40.0, 1.0].map(::hdr::nits_to_pq);
    let y = kr * r + (1.0 - kr - kb) * g + kb * b;
    let chroma = |difference: f32, k: f32| 512.0 + 896.0 * difference / (2.0 * (1.0 - k));
    let codes = [64.0 + 876.0 * y, chroma(b - y, kb), chroma(r - y, kr)];
    let mut green = hdr10_picture(|plane, _| codes[plane].round() as u16);
    assert!(shot(0, mastering).attach(&mut green));
    green
}

/// A shot's tone detail is worked out as the CPU works it out, on a
/// picture the size it's encoded at: within a code, where without it the
/// stripes would be codes apart.
#[test]
fn works_out_a_shots_tone_detail_as_the_cpu_does() {
    for ten_bit in [false, true] {
        let mut encoder = encoder((64, 32), ten_bit, None, false);
        let detailed = striped_shot(4095);
        let cpu = encoder.on_cpu(another(&detailed), None, None).unwrap();
        let made = on_gpu(&mut encoder, another(&detailed), None, None, false);
        if let Err(err) = near(&made, &cpu, 0.2, 1) {
            panic!("10-bit {ten_bit}: {err}");
        }
        let without = encoder.on_cpu(striped_shot(0), None, None).unwrap();
        let (_, largest) = apart(&made, &without);
        let unit = if ten_bit { 4 } else { 1 };
        assert!(largest > 3 * unit, "10-bit {ten_bit}: {largest} apart");
    }
}

/// A shot's tone detail is held within the picture its level 5 gives, as
/// the CPU holds it, within a code, the picture as it is or cropped. Bars
/// bright or black change none of it. Without a level 5, the bars change
/// its edges, codes apart.
#[test]
fn holds_a_shots_tone_detail_within_its_picture_as_the_cpu_does() {
    let active = ::hdr::ActiveArea::new([0, 0, 8, 8], [64, 32]);
    // 2 rows from the top and bottom, which leaves bars of 6.
    let cropped = Adjustments {
        crop: Some(64.0 / 28.0),
        ..Adjustments::default()
    };
    for ten_bit in [false, true] {
        for (adjustments, size, rows) in
            [(None, (64, 32), 8..24), (Some(&cropped), (64, 28), 6..22)]
        {
            let mut encoder = encoder(size, ten_bit, None, false);
            let bright = barred_shot(1000.0, active);
            let cpu = encoder.on_cpu(another(&bright), adjustments, None).unwrap();
            let made = on_gpu(&mut encoder, another(&bright), adjustments, None, false);
            // 1,000-nit bars round the other way more often than stripes.
            if let Err(err) = near(&made, &cpu, 0.5, 1) {
                panic!("10-bit {ten_bit}, {size:?}: {err}");
            }
            let dark = barred_shot(0.0, active);
            let cpu_dark = encoder.on_cpu(another(&dark), adjustments, None).unwrap();
            let made_dark = on_gpu(&mut encoder, dark, adjustments, None, false);
            let picture = |frame: &frame::Video| rows_of(frame, rows.clone());
            assert_eq!(
                picture(&made),
                picture(&made_dark),
                "10-bit {ten_bit}, {size:?}"
            );
            assert_eq!(
                picture(&cpu),
                picture(&cpu_dark),
                "10-bit {ten_bit}, {size:?}"
            );
        }
        let mut encoder = encoder((64, 32), ten_bit, None, false);
        let bright = on_gpu(&mut encoder, barred_shot(1000.0, None), None, None, false);
        let dark = on_gpu(&mut encoder, barred_shot(0.0, None), None, None, false);
        let (bright, dark) = (rows_of(&bright, 8..24), rows_of(&dark, 8..24));
        let largest = bright.iter().zip(&dark).map(|(a, b)| a.abs_diff(*b)).max();
        let unit = if ten_bit { 4 } else { 1 };
        assert!(
            largest > Some(3 * unit),
            "10-bit {ten_bit}: {largest:?} apart"
        );
    }
}

/// A shot mastered on a BT.2020 display, by its level 9, squeezes
/// BT.2020's green into BT.709's gamut as the CPU squeezes it, within a
/// code, where without its level 9 the green would be codes apart. Every
/// sample of a plane is the same, so one that rounds the other way is all
/// of them.
#[test]
fn squeezes_a_shots_colors_into_bt709s_gamut_as_the_cpu_does() {
    let bt2020 = ::hdr::Gamut::of_level9(2, [[0; 2]; 3]);
    for ten_bit in [false, true] {
        let mut encoder = encoder((64, 32), ten_bit, None, false);
        let mastered = green_shot(bt2020);
        let cpu = encoder.on_cpu(another(&mastered), None, None).unwrap();
        let made = on_gpu(&mut encoder, another(&mastered), None, None, false);
        if let Err(err) = near(&made, &cpu, 1.0, 1) {
            panic!("10-bit {ten_bit}: {err}");
        }
        let without = encoder.on_cpu(green_shot(None), None, None).unwrap();
        let (_, largest) = apart(&made, &without);
        let unit = if ten_bit { 4 } else { 1 };
        assert!(largest > 3 * unit, "10-bit {ten_bit}: {largest} apart");
    }
}
