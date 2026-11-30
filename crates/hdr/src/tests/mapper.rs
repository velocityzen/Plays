use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::{pq_to_nits, testing};

fn close(a: f32, b: f32, tolerance: f32) -> bool {
    (a - b).abs() <= tolerance
}

#[test]
fn maps_hdr_greys_to_sdr() {
    let code = |signal: f32| (signal * 65535.0).round() as u16;
    for transfer in [Transfer::Pq, Transfer::Hlg] {
        let mapper = ToneMapper::new(transfer);
        assert_eq!(mapper.pixel([0; 3]), [0, 0, 0, 255]);
        // Reference white comes out just under SDR white...
        let white = match transfer {
            Transfer::Pq => 0.5806,
            Transfer::Hlg => 0.75,
        };
        let [b, g, r, _] = mapper.pixel([code(white); 3]);
        assert!(
            r == g && g == b && (235..=250).contains(&r),
            "{transfer:?}: {r}"
        );
        // ...and the brightest highlights just under the top, not clipped
        // far below it.
        let [b, ..] = mapper.pixel([u16::MAX; 3]);
        assert!((250..=255).contains(&b), "{transfer:?}: {b}");
    }
}

/// Highlights up to a video's peak stay apart, where without it they'd
/// all be white: worked out as below, for videos mastered at 300, 1,000
/// and 4,000 nits.
#[test]
fn highlights_stay_apart_up_to_a_known_peak() {
    let code = |signal: f32| (signal * 65535.0).round() as u16;
    let cases = [
        (None, 0.649_86, 255, "390 nits, unknown peak"),
        (Some(1000.0), 0.580_69, 240, "reference white"),
        (Some(1000.0), 0.649_86, 250, "390 nits"),
        (Some(1000.0), 0.696_29, 253, "600 nits"),
        (Some(1000.0), 0.751_83, 255, "1,000 nits, the peak"),
        (Some(4000.0), 0.751_83, 253, "1,000 nits, under the peak"),
        (Some(4000.0), 0.902_57, 255, "4,000 nits, the peak"),
        (Some(300.0), 0.621_86, 255, "300 nits, a dim master's peak"),
    ];
    for (peak, signal, expected, what) in cases {
        let mut mapper = ToneMapper::new(Transfer::Pq);
        mapper.set_peak(peak);
        let [_, g, ..] = mapper.pixel([code(signal); 3]);
        assert!(
            g.abs_diff(expected) <= 1,
            "{what} of {peak:?}: {g}, not {expected}"
        );
    }
}

#[test]
fn applies_gamma_after_tone_mapping() {
    let mut mapper = ToneMapper::new(Transfer::Pq);
    let code = |signal: f32| (signal * 65535.0).round() as u16;
    // A grey a stop under reference white.
    let grey = [code(0.5); 3];
    let plain = mapper.pixel(grey)[1];
    mapper.set_gamma(1.5);
    assert!(mapper.pixel(grey)[1] > plain + 20);
    assert_eq!(mapper.pixel([0; 3]), [0, 0, 0, 255]);
    mapper.set_gamma(1.0);
    assert_eq!(mapper.pixel(grey)[1], plain);
}

/// Signals and the sRGB bytes they must come out as, worked out apart
/// from this code from the standards: ST 2084 for PQ, BT.2100 for HLG
/// with its OOTF on a 1000-nit display, BT.2087's matrix from BT.2020 to
/// BT.709, sRGB's encoding, and Plays' own tone curve above 0.75 of SDR
/// white. A byte either way is rounding.
#[test]
fn lands_known_signals_on_known_srgb() {
    let cases: &[(Transfer, [f32; 3], [u8; 3], &str)] = &[
        (Transfer::Pq, [0.25; 3], [44; 3], "5 nits"),
        (Transfer::Pq, [0.4; 3], [111; 3], "32 nits"),
        (Transfer::Pq, [0.5081; 3], [186; 3], "100 nits"),
        (
            Transfer::Pq,
            [0.5806; 3],
            [244; 3],
            "reference white, eased",
        ),
        (Transfer::Pq, [0.65; 3], [255; 3], "390 nits, white"),
        (Transfer::Hlg, [0.25; 3], [61; 3], "10 nits"),
        (Transfer::Hlg, [0.5; 3], [137; 3], "51 nits"),
        (Transfer::Hlg, [0.75; 3], [244; 3], "reference white, eased"),
        (Transfer::Hlg, [0.9; 3], [255; 3], "522 nits, white"),
        (
            Transfer::Pq,
            [0.46207, 0.27135, 0.17665],
            [186, 0, 0],
            "BT.709 red at 100 nits",
        ),
        (
            Transfer::Hlg,
            [0.29336, 0.4902, 0.15165],
            [0, 136, 0],
            "BT.709 green at 50 nits",
        ),
    ];
    let code = |signal: f32| (signal * 65535.0).round() as u16;
    for &(transfer, signal, expected, what) in cases {
        let [b, g, r, a] = ToneMapper::new(transfer).pixel(signal.map(code));
        let near = [r, g, b]
            .iter()
            .zip(expected)
            .all(|(&got, want)| got.abs_diff(want) <= 1);
        assert!(
            near && a == 255,
            "{transfer:?} {what}: {:?}, not {expected:?}",
            [r, g, b]
        );
    }
}

/// Gamma bends the sRGB signal after tone mapping: worked out as above.
#[test]
fn known_signals_with_gamma() {
    let code = |signal: f32| (signal * 65535.0).round() as u16;
    let cases = [
        (Transfer::Pq, 0.4, 1.5, 147),
        (Transfer::Pq, 0.4, 0.8, 90),
        (Transfer::Pq, 0.5806, 1.5, 248),
        (Transfer::Hlg, 0.5, 1.5, 168),
        (Transfer::Hlg, 0.5, 0.8, 117),
    ];
    for (transfer, signal, gamma, expected) in cases {
        let mut mapper = ToneMapper::new(transfer);
        mapper.set_gamma(gamma);
        let [_, g, ..] = mapper.pixel([code(signal); 3]);
        assert!(
            g.abs_diff(expected) <= 1,
            "{transfer:?} {signal} at gamma {gamma}: {g}, not {expected}"
        );
    }
}

#[test]
fn reads_pq_between_table_entries() {
    let mapper = ToneMapper::new(Transfer::Pq);
    for signal in [0.0, 0.1234, 0.5806, 0.9, 1.0] {
        let exact = pq_to_nits(signal) / REFERENCE_WHITE_NITS;
        let read = mapper.pq_light(signal);
        assert!(
            close(read, exact, exact * 1e-3 + 1e-7),
            "{signal}: {read} {exact}"
        );
    }
}

#[test]
fn maps_a_row_pixel_by_pixel_as_far_as_both_go() {
    let mapper = ToneMapper::new(Transfer::Pq);
    let white = (0.5806f32 * 65535.0).round() as u16;
    let pixels = [[0; 3], [white; 3], [u16::MAX; 3]];
    let mut rgb48: Vec<u8> = pixels
        .iter()
        .flatten()
        .flat_map(|c| c.to_le_bytes())
        .collect();
    // Half a pixel over, which isn't read.
    rgb48.extend([0xff; 3]);
    let mut bgra = vec![7; 2 * 4 + 3];
    mapper.row(&rgb48, &mut bgra);
    assert_eq!(&bgra[..4], &mapper.pixel(pixels[0]));
    assert_eq!(&bgra[4..8], &mapper.pixel(pixels[1]));
    assert_eq!(&bgra[8..], &[7; 3]);
}

#[test]
fn reshapes_a_row_through_pq() {
    let reshaping = testing::reshaping();
    let mapper = ToneMapper::new(Transfer::Pq);
    // Black, then a neutral that reshapes to PQ's reference white (in the
    // second piece of the luma curve, x² / 2 + 1/4).
    let white = 0.5806f32;
    let code = |v: f32| ((v * 65536.0).round() as u16).to_le_bytes();
    let luma = [code(0.0), code(((white - 0.25) * 2.0).sqrt())].concat();
    let chroma = [code(testing::NEUTRAL); 2].concat();
    let mut bgra = [0; 8];
    mapper.reshaped_row(&reshaping, [&luma, &chroma, &chroma], &mut bgra);
    let [b, g, r, a] = bgra[4..] else {
        unreachable!()
    };
    assert_eq!(bgra[3], 255);
    assert!(bgra[..3].iter().all(|&c| c <= 1), "{bgra:?}");
    assert_eq!(a, 255);
    assert!(r.abs_diff(g) <= 1 && g.abs_diff(b) <= 1, "{bgra:?}");
    // Reference white comes out just under SDR white, as for HDR10.
    assert!((235..=250).contains(&g), "{bgra:?}");
}

#[test]
fn gamma_bends_highlights_toward_white_and_keeps_the_sign() {
    // HDR highlights bend the other way round, toward white.
    assert!(apply_gamma(2.0, 1.5) < 2.0 && apply_gamma(2.0, 0.67) > 2.0);
    assert_eq!(apply_gamma(-0.25, 2.0), -0.5);
    assert_eq!(apply_gamma(0.5, 1.0), 0.5);
}

/// Light worked out exactly, tone mapped in BT.709 as blue, green, red:
/// what a row encodes.
fn tone_mapped(light: [f32; 3], peak: Option<f32>) -> [f32; 3] {
    let peak = peak.map(|nits| nits / REFERENCE_WHITE_NITS);
    let [r, g, b] = crate::tone_map(crate::bt2020_to_bt709(light), 1.0, peak);
    [b, g, r]
}

/// Whether `bgra` is `light` encoded by `mapper`'s table, within a
/// thousandth of the light (and a millionth of SDR white) and a byte.
fn encodes(mapper: &ToneMapper, light: [f32; 3], bgra: &[u8]) -> bool {
    let at = |c: f32| ((c.clamp(0.0, 1.0) * ENCODE_STEPS as f32 + 0.5) as usize).min(ENCODE_STEPS);
    let near = |c: f32, got: u8| {
        let bytes = &mapper.encode[at(c * 0.999 - 1e-6)..=at(c * 1.001 + 1e-6)];
        let (low, high) = (bytes.iter().min().unwrap(), bytes.iter().max().unwrap());
        (low.saturating_sub(1)..=high.saturating_add(1)).contains(&got)
    };
    light.iter().zip(bgra).all(|(&c, &got)| near(c, got)) && bgra[3] == 255
}

fn transfer(tc: &TestCase) -> Transfer {
    if tc.draw(gs::booleans()) {
        Transfer::Pq
    } else {
        Transfer::Hlg
    }
}

/// A video's peak in nits, if it says, from reference white to PQ's.
fn peak(tc: &TestCase) -> Option<f32> {
    tc.draw(gs::booleans()).then(|| {
        tc.draw(
            gs::floats::<f32>()
                .min_value(REFERENCE_WHITE_NITS)
                .max_value(crate::PQ_PEAK_NITS),
        )
    })
}

#[hegel::test]
fn a_row_comes_out_as_its_curves_work_out(tc: TestCase) {
    let (transfer, peak) = (transfer(&tc), peak(&tc));
    let gamma = tc.draw(gs::floats::<f32>().min_value(0.5).max_value(2.0));
    let pixels = tc.draw(gs::vecs(gs::arrays::<_, _, 3>(gs::integers::<u16>())).max_size(40));
    let mut mapper = ToneMapper::new(transfer);
    mapper.set_peak(peak);
    mapper.set_gamma(gamma);
    let rgb48: Vec<u8> = pixels
        .iter()
        .flatten()
        .flat_map(|c| c.to_le_bytes())
        .collect();
    // A pixel more than there are, which stays as it was.
    let mut bgra = vec![7; (pixels.len() + 1) * 4];
    mapper.row(&rgb48, &mut bgra);
    for (&rgb, out) in pixels.iter().zip(bgra.chunks(4)) {
        let signal = rgb.map(|c| f32::from(c) / 65535.0);
        let nits = match transfer {
            Transfer::Pq => signal.map(pq_to_nits),
            Transfer::Hlg => crate::hlg_scene_to_nits(signal.map(crate::hlg_to_scene)),
        };
        let light = tone_mapped(nits.map(|nits| nits / REFERENCE_WHITE_NITS), peak);
        assert!(
            encodes(&mapper, light, out),
            "{transfer:?} {rgb:?} of {peak:?} at gamma {gamma}: {out:?}, not {light:?}"
        );
    }
    assert_eq!(&bgra[pixels.len() * 4..], &[7; 4]);
}

#[hegel::test]
fn a_reshaped_row_comes_out_as_its_curves_work_out(tc: TestCase) {
    let reshaping = if tc.draw(gs::booleans()) {
        testing::reshaping()
    } else {
        testing::streamed_reshaping()
    };
    let peak = peak(&tc);
    let pixels = tc.draw(gs::vecs(gs::arrays::<_, _, 3>(gs::integers::<u16>())).max_size(40));
    let mut mapper = ToneMapper::new(Transfer::Pq);
    mapper.set_peak(peak);
    let plane = |c: usize| -> Vec<u8> { pixels.iter().flat_map(|p| p[c].to_le_bytes()).collect() };
    let planes = [plane(0), plane(1), plane(2)];
    let mut bgra = vec![7; (pixels.len() + 1) * 4];
    mapper.reshaped_row(&reshaping, planes.each_ref().map(Vec::as_slice), &mut bgra);
    for (&codes, out) in pixels.iter().zip(bgra.chunks(4)) {
        let samples = codes.map(|c| f32::from(c) / 65536.0);
        let nits = reshaping.lms_to_rgb(reshaping.lms_signal(samples).map(pq_to_nits));
        let light = tone_mapped(nits.map(|nits| nits / REFERENCE_WHITE_NITS), peak);
        assert!(
            encodes(&mapper, light, out),
            "{codes:?} of {peak:?}: {out:?}, not {light:?}"
        );
    }
    assert_eq!(&bgra[pixels.len() * 4..], &[7; 4]);
}
