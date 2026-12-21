use ::hdr::testing::{attach_rpu, profile5};

use super::*;
use crate::hdr::{REFERENCE_WHITE_NITS, pq_to_nits};

#[cfg(target_os = "macos")]
#[path = "dovi+macos.rs"]
mod macos;

/// A profile 5 frame of one color all over, its luma and chroma `codes`
/// (10-bit), with `profile5`'s RPU as side data, mastered on a display
/// whose peak is `source_max_pq`.
pub fn rpu_frame(size: (u32, u32), codes: [u16; 3], source_max_pq: u16) -> frame::Video {
    use ffmpeg::util::format::Pixel;

    let (header, mapping, mut color) = profile5();
    color.source_max_pq = source_max_pq;
    let mut frame = frame::Video::new(Pixel::P010LE, size.0, size.1);
    for (plane, codes) in [(0, &codes[..1]), (1, &codes[1..])] {
        let (data, stride) = ffmpeg_safe::plane_mut(&mut frame, plane).unwrap();
        for row in data.chunks_mut(stride) {
            for (x, sample) in row.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                *sample = (codes[x % codes.len()] << 6).to_le_bytes();
            }
        }
    }
    attach_rpu(&mut frame, &header, &mapping, &color, None);
    frame
}

#[test]
fn reshapes_ipt_however_its_tagged() {
    use ffmpeg::util::color::{Primaries, Range, Space, TransferCharacteristic};

    let tagged = |space, transfer| {
        let mut frame = rpu_frame((4, 2), [512; 3], 3079);
        frame.set_color_range(Range::JPEG);
        frame.set_color_space(space);
        frame.set_color_primaries(Primaries::BT2020);
        frame.set_color_transfer_characteristic(transfer);
        reshaping(&frame).is_some()
    };
    // Profile 5, untagged.
    assert!(reshaping(&rpu_frame((4, 2), [512; 3], 3079)).is_some());
    // Profile 20: IPT-C2, though PQ.
    assert!(tagged(Space::IPT_C2, TransferCharacteristic::SMPTE2084));
    // Profile 8: HDR10 or HLG, shown as it is.
    for transfer in [
        TransferCharacteristic::SMPTE2084,
        TransferCharacteristic::ARIB_STD_B67,
    ] {
        assert!(!tagged(Space::BT2020NCL, transfer), "{transfer:?}");
    }
}

#[test]
fn renders_planes_through_the_tone_mapper() {
    let reshaping = ::hdr::testing::reshaping();
    let mut mapper = ToneMapper::new(Transfer::Pq);
    // One pixel, neutral, that reshapes to PQ's reference white (in the
    // second piece of the luma curve, x² / 2 + 1/4).
    let neutral = ::hdr::testing::NEUTRAL;
    let white = 0.5806f32;
    let plane = |v: f32| ((v * 65536.0).round() as u16).to_le_bytes().to_vec();
    let (y, c) = (plane(((white - 0.25) * 2.0).sqrt()), plane(neutral));
    let out = render(&reshaping, &mut mapper, [(&y, 2), (&c, 2), (&c, 2)], 1, 1);
    let [b, g, r, a] = out[..4] else {
        unreachable!()
    };
    assert_eq!(a, 255);
    assert!(r.abs_diff(g) <= 1 && g.abs_diff(b) <= 1, "{out:?}");
    // Reference white comes out under SDR white, as for HDR10.
    assert!((228..=238).contains(&g), "{out:?}");
    assert!((pq_to_nits(white) - REFERENCE_WHITE_NITS).abs() < 1.0);
}

/// Render 10-bit base layer codes (I, P, T per pixel, row by row) as the
/// decoder hands them over: in the top bits of 16-bit planes whose rows
/// are padded with junk. Returns RGB per pixel.
fn render_codes(codes: &[[u16; 3]], width: usize) -> Vec<[u8; 3]> {
    render_shot(codes, width, None)
}

/// `render_codes`, by `shot`'s curve where there's one.
fn render_shot(codes: &[[u16; 3]], width: usize, shot: Option<&::hdr::ShotCurve>) -> Vec<[u8; 3]> {
    let height = codes.len() / width;
    let stride = width * 2 + 6;
    let planes: [Vec<u8>; 3] = std::array::from_fn(|c| {
        let mut plane = vec![0xff; stride * height];
        for (i, pixel) in codes.iter().enumerate() {
            let at = (i / width) * stride + (i % width) * 2;
            plane[at..at + 2].copy_from_slice(&(pixel[c] << 6).to_le_bytes());
        }
        plane
    });
    let mut mapper = ToneMapper::new(Transfer::Pq);
    mapper.set_shot_curve(shot);
    let planes = [0, 1, 2].map(|c| (planes[c].as_slice(), stride));
    let out = render(
        &::hdr::testing::reshaping(),
        &mut mapper,
        planes,
        width,
        height,
    );
    let (pixels, _) = out.as_chunks::<4>();
    assert!(pixels.iter().all(|&[.., a]| a == 255));
    pixels.iter().map(|&[b, g, r, _]| [r, g, b]).collect()
}

#[test]
fn renders_a_known_frame() {
    // Colors put into IPTPQc2 and through this frame's curves backwards
    // to 10-bit codes, the way an encoder makes a profile 5 picture. The
    // bytes they should come back as were worked out apart from this
    // code, from the standards (ST 2084, the IPTPQc2 matrices, BT.2087,
    // sRGB) and the tone curve, for the codes as rounded; where the
    // rounding moves a color, it's by a step or two.
    let frame: [([u16; 3], [u8; 3]); 8] = [
        // Black.
        ([0, 464, 464], [0, 0, 0]),
        // Reference white, under SDR white as for HDR10.
        ([833, 464, 464], [234, 233, 232]),
        // Grey at 20 nits.
        ([366, 464, 464], [89, 89, 88]),
        // A skin tone, BT.709 (60, 40, 30) nits.
        ([432, 481, 492], [148, 123, 107]),
        // BT.709 red at 100 nits, as HDR10 shows it.
        ([341, 632, 623], [186, 0, 0]),
        // BT.709 green at 50 nits.
        ([387, 365, 588], [4, 136, 1]),
        // BT.709 blue at 20 nits.
        ([214, 418, 304], [0, 0, 88]),
        // Yellow at 400 nits, well over SDR white.
        ([866, 423, 632], [252, 252, 0]),
    ];
    let codes: Vec<_> = frame.iter().map(|(codes, _)| *codes).collect();
    let rendered = render_codes(&codes, 4);
    for ((codes, want), got) in frame.iter().zip(rendered) {
        let close = want.iter().zip(got).all(|(&a, b)| a.abs_diff(b) <= 1);
        assert!(close, "{codes:?}: want {want:?}, got {got:?}");
    }
}

#[test]
fn chroma_tints_the_way_ipt_says() {
    // Reference white grey, then its P (red against green) and T (yellow
    // against blue) codes moved either way.
    let [grey, more_p, less_p, more_t, less_t] = render_codes(
        &[
            [833, 464, 464],
            [833, 504, 464],
            [833, 424, 464],
            [833, 464, 504],
            [833, 464, 424],
        ],
        5,
    )[..] else {
        unreachable!()
    };
    let [r, g, b] = grey.map(i32::from);
    assert!((r - g).abs() <= 2 && (g - b).abs() <= 2, "{grey:?}");
    let most = |c: [u8; 3]| (0..3).max_by_key(|&i| c[i]).unwrap();
    let least = |c: [u8; 3]| (0..3).min_by_key(|&i| c[i]).unwrap();
    assert_eq!((most(more_p), least(more_p)), (0, 1), "redder: {more_p:?}");
    assert_eq!((most(less_p), least(less_p)), (1, 0), "greener: {less_p:?}");
    assert_eq!(least(more_t), 2, "yellower: {more_t:?}");
    assert_eq!(most(less_t), 2, "bluer: {less_t:?}");
}

/// A shot's tone detail is worked out on the whole picture first: fine
/// stripes of IPT, by a shot that keeps all of it, come out further apart
/// than by one that keeps none, and alike where they're flat.
#[test]
fn works_out_a_shots_tone_detail_first() {
    let shot = |tone_detail| {
        let trim = ::hdr::Trim {
            tone_detail,
            ..::hdr::Trim::new(2081, [2048; 5])
        };
        ::hdr::ShotCurve::new([0, 1229, 3079], [2048; 3], 3079, &[trim])
    };
    let width: usize = 20;
    let neutral = (::hdr::testing::NEUTRAL * 1024.0).round() as u16;
    let stripe = |i: usize| if i.is_multiple_of(2) { 800 } else { 860 };
    let stripes: Vec<[u16; 3]> = (0..width * 6)
        .map(|i| [stripe(i), neutral, neutral])
        .collect();
    let apart =
        |out: &[[u8; 3]]| i32::from(out[2 * width + 11][1]) - i32::from(out[2 * width + 10][1]);
    let with = render_shot(&stripes, width, Some(&shot(4095)));
    let without = render_shot(&stripes, width, Some(&shot(0)));
    assert!(
        apart(&with) > apart(&without),
        "{} {}",
        apart(&with),
        apart(&without)
    );
    let flat = vec![[830, neutral, neutral]; width * 6];
    let with = render_shot(&flat, width, Some(&shot(4095)));
    let without = render_shot(&flat, width, Some(&shot(0)));
    for (a, b) in with.iter().zip(&without) {
        assert!(
            a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 1),
            "{a:?} {b:?}"
        );
    }
}
