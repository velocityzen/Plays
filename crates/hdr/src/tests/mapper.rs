use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::shot::{GRADED_WHITE_NITS, TABLE_STEPS, saturated, six_vectored};
use crate::{CmVersion, MAX_ANCHORS, Primaries, ShotCurve, Trim, nits_to_pq, pq_to_nits, testing};

fn close(a: f32, b: f32, tolerance: f32) -> bool {
    (a - b).abs() <= tolerance
}

#[test]
fn maps_hdr_greys_to_sdr() {
    let code = |signal: f32| (signal * 65535.0).round() as u16;
    for transfer in [Transfer::Pq, Transfer::Hlg] {
        let mapper = ToneMapper::new(transfer);
        assert_eq!(mapper.pixel([0; 3]), [0, 0, 0, 255]);
        // Reference white comes out under SDR white, Reinhard's knee being
        // at half of it...
        let white = match transfer {
            Transfer::Pq => 0.5806,
            Transfer::Hlg => 0.75,
        };
        let [b, g, r, _] = mapper.pixel([code(white); 3]);
        assert!(
            r == g && g == b && (228..=238).contains(&r),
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
        (None, 0.649_86, 252, "390 nits, unknown peak"),
        (Some(1000.0), 0.580_69, 225, "reference white"),
        (Some(1000.0), 0.649_86, 241, "390 nits"),
        (Some(1000.0), 0.696_29, 248, "600 nits"),
        (Some(1000.0), 0.751_83, 255, "1,000 nits, the peak"),
        (Some(4000.0), 0.751_83, 250, "1,000 nits, under the peak"),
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

/// A scene of titles on black as HDR10+ gives it, its brightest 110 nits,
/// made for a 400-nit display, its knee at black and its anchors along a
/// straight line, fits its titles to an SDR screen no darker than BT.2390
/// fits them.
#[test]
fn an_hdr10_plus_scene_of_titles_on_black_shows_its_titles() {
    let code = |nits: f32| (nits_to_pq(nits) * 65535.0).round() as u16;
    let anchors: Vec<f32> = (1..=9).map(|a| a as f32 / 10.0).collect();
    let made = SceneCurve::new(400.0, 110.1, [0.0; 2], &anchors).unwrap();
    let mut frame = ffmpeg_next::frame::Video::new(ffmpeg_next::format::Pixel::YUV420P10LE, 2, 2);
    assert!(made.attach(&mut frame));
    let curve = SceneCurve::of(&frame).expect("the scene's curve");
    let mapper = |curve: Option<&SceneCurve>| {
        let mut mapper = ToneMapper::new(Transfer::Pq);
        mapper.set_peak(Some(1000.0));
        mapper.set_curve(curve);
        mapper.set_tone_curve(ToneCurve::Bt2390);
        mapper
    };
    let (by_scene, by_bt2390) = (mapper(Some(&curve)), mapper(None));
    for nits in [1.0, 20.0, 110.0] {
        let [_, shown, ..] = by_scene.pixel([code(nits); 3]);
        let [_, bt2390, ..] = by_bt2390.pixel([code(nits); 3]);
        assert!(
            shown >= bt2390 && shown > 0,
            "{nits} nits: {shown}, BT.2390's {bt2390}"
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
/// BT.709, sRGB's encoding, and Reinhard's curve above half of SDR white.
/// A byte either way is rounding.
#[test]
fn lands_known_signals_on_known_srgb() {
    let cases: &[(Transfer, [f32; 3], [u8; 3], &str)] = &[
        (Transfer::Pq, [0.25; 3], [44; 3], "5 nits"),
        (Transfer::Pq, [0.4; 3], [111; 3], "32 nits"),
        (Transfer::Pq, [0.5081; 3], [186; 3], "100 nits"),
        (
            Transfer::Pq,
            [0.5806; 3],
            [233; 3],
            "reference white, eased",
        ),
        (Transfer::Pq, [0.65; 3], [252; 3], "390 nits, nearly white"),
        (Transfer::Hlg, [0.25; 3], [61; 3], "10 nits"),
        (Transfer::Hlg, [0.5; 3], [137; 3], "51 nits"),
        (Transfer::Hlg, [0.75; 3], [233; 3], "reference white, eased"),
        (Transfer::Hlg, [0.9; 3], [254; 3], "522 nits, nearly white"),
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

/// One red, coded in each of the primaries a picture can have, comes out
/// alike: 80, 20 and 10 nits of sRGB's red, green and blue, under the knee,
/// worked out apart from this code. Taken for BT.2020, P3's is redder.
#[test]
fn a_color_lands_alike_from_any_primaries() {
    let cases = [
        (Primaries::Bt2020, [0.45316, 0.37305, 0.31445]),
        (Primaries::DisplayP3, [0.47182, 0.36526, 0.31372]),
        (Primaries::Bt709, [0.48586, 0.35701, 0.2997]),
    ];
    let mut mapper = ToneMapper::new(Transfer::Pq);
    for (primaries, signal) in cases {
        let signal = signal.map(|s: f32| (s * 65535.0).round() as u16);
        mapper.set_primaries(primaries);
        let [b, g, r, _] = mapper.pixel(signal);
        let near = [r, g, b]
            .iter()
            .zip([168, 88, 63])
            .all(|(&got, want): (&u8, u8)| got.abs_diff(want) <= 1);
        assert!(near, "{primaries:?}: {:?}", [r, g, b]);
        mapper.set_primaries(Primaries::Bt2020);
        let [_, _, mistaken, _] = mapper.pixel(signal);
        assert_eq!(mistaken > r + 4, primaries != Primaries::Bt2020);
    }
}

/// Gamma bends the sRGB signal after tone mapping: worked out as above.
#[test]
fn known_signals_with_gamma() {
    let code = |signal: f32| (signal * 65535.0).round() as u16;
    let cases = [
        (Transfer::Pq, 0.4, 1.5, 147),
        (Transfer::Pq, 0.4, 0.8, 90),
        (Transfer::Pq, 0.5806, 1.5, 240),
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
    mapper.row(0, &rgb48, &mut bgra);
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
    mapper.reshaped_row(&reshaping, 0, [&luma, &chroma, &chroma], &mut bgra);
    let [b, g, r, a] = bgra[4..] else {
        unreachable!()
    };
    assert_eq!(bgra[3], 255);
    assert!(bgra[..3].iter().all(|&c| c <= 1), "{bgra:?}");
    assert_eq!(a, 255);
    assert!(r.abs_diff(g) <= 1 && g.abs_diff(b) <= 1, "{bgra:?}");
    // Reference white comes out under SDR white, as for HDR10.
    assert!((228..=238).contains(&g), "{bgra:?}");
}

#[test]
fn gamma_bends_highlights_toward_white_and_keeps_the_sign() {
    // HDR highlights bend the other way round, toward white.
    assert!(apply_gamma(2.0, 1.5) < 2.0 && apply_gamma(2.0, 0.67) > 2.0);
    assert_eq!(apply_gamma(-0.25, 2.0), -0.5);
    assert_eq!(apply_gamma(0.5, 1.0), 0.5);
}

/// Whether `bgra` is `light` encoded by `mapper`'s table, within a
/// thousandth of the light, `slack`, and a byte.
fn encodes(mapper: &ToneMapper, light: [f32; 3], bgra: &[u8], slack: Slack) -> bool {
    let at = |c: f32| ((c.clamp(0.0, 1.0) * ENCODE_STEPS as f32 + 0.5) as usize).min(ENCODE_STEPS);
    let (low, high) = slack.around();
    let near = |c: f32, got: u8| {
        let bytes = &mapper.encode[at(low(c))..=at(high(c))];
        let (low, high) = (bytes.iter().min().unwrap(), bytes.iter().max().unwrap());
        (low.saturating_sub(1)..=high.saturating_add(1)).contains(&got)
    };
    light.iter().zip(bgra).all(|(&c, &got)| near(c, got)) && bgra[3] == 255
}

/// The primaries an HDR picture can say it has.
const PRIMARIES: [Primaries; 3] = [Primaries::DisplayP3, Primaries::Bt709, Primaries::Bt2020];

/// `nits` in `primaries` as light in BT.2020's, relative to SDR white.
fn light_of(nits: [f32; 3], primaries: Primaries) -> [f32; 3] {
    by_rows(
        primaries.to_bt2020(),
        nits.map(|nits| nits / REFERENCE_WHITE_NITS),
    )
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

/// HDR10+'s curve for a scene, if there is one: any it could give, its
/// anchors rising.
fn scene_curve(tc: &TestCase) -> Option<SceneCurve> {
    tc.draw(gs::booleans()).then(|| {
        let nits = || {
            tc.draw(
                gs::floats::<f32>()
                    .min_value(REFERENCE_WHITE_NITS)
                    .max_value(crate::PQ_PEAK_NITS),
            )
        };
        let unit = || tc.draw(gs::floats::<f32>().min_value(0.0).max_value(1.0));
        let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(MAX_ANCHORS));
        let mut anchors: Vec<f32> = (0..count).map(|_| unit()).collect();
        anchors.sort_by(f32::total_cmp);
        let knee = [
            tc.draw(gs::floats::<f32>().min_value(0.0).max_value_exclusive(1.0)),
            unit(),
        ];
        SceneCurve::new(nits(), nits(), knee, &anchors).unwrap()
    })
}

/// Maybe Dolby Vision's curve for a shot, any of its 12-bit codes, with
/// level 3's offsets and up to two trims.
fn shot_curve(tc: &TestCase) -> Option<ShotCurve> {
    tc.draw(gs::booleans()).then(|| {
        let code = || tc.draw(gs::integers::<u16>().max_value(4095));
        let mut level1 = [code(), code(), code()];
        level1.sort_unstable();
        let level3 = [code(), code(), code()];
        let count = tc.draw(gs::integers::<usize>().min_value(0).max_value(2));
        let trims: Vec<Trim> = (0..count)
            .map(|_| Trim {
                target: code(),
                codes: std::array::from_fn(|_| code()),
                mid_contrast: code(),
                vectors: std::array::from_fn(|_| {
                    std::array::from_fn(|_| tc.draw(gs::integers::<u8>()))
                }),
                tone_detail: code(),
                black: code(),
                primaries: Primaries::of_index(tc.draw(gs::integers::<u8>().max_value(3))),
            })
            .collect();
        let version = if tc.draw(gs::booleans()) {
            CmVersion::V4_0
        } else {
            CmVersion::V2_9
        };
        ShotCurve::new(level1, level3, code(), &trims).for_version(version)
    })
}

/// One of the crate's own curves (`profile`).
fn tone_curve(tc: &TestCase) -> ToneCurve {
    ToneCurve::ALL[tc.draw(
        gs::integers::<usize>()
            .min_value(0)
            .max_value(ToneCurve::ALL.len() - 1),
    )]
}

/// What the table of an own curve may be off by near black, in SDR white.
const TABLED_BLACK: f32 = 1e-3;

/// How far a row's light may be from its curves worked out, besides a
/// thousandth of it: `relative` more of it, and `absolute` of SDR white.
#[derive(Clone, Copy, Debug)]
struct Slack {
    relative: f32,
    absolute: f32,
}

impl Slack {
    /// The least and the most light `c` may come out as.
    fn around(self) -> (impl Fn(f32) -> f32, impl Fn(f32) -> f32) {
        let Self { relative, absolute } = self;
        (
            move |c: f32| c * (0.999 - relative) - absolute,
            move |c: f32| c * (1.001 + relative) + absolute,
        )
    }
}

/// The slack the row's light for BT.2020 `light` has: what the table it's
/// looked up in may be off by. A shot's table is within 2e-3 of the light,
/// or of a hundredth of SDR white where it's fainter (`tests/shot.rs`),
/// but for what `faint` adds; its trims' saturation may make that up to
/// four times as much in a channel. A scene's is within 1e-4 and a
/// millionth (`tests/curve.rs`), and what its steps can be off by where
/// its curve bends sharply (`Fitted::table_off_by`); an own curve's within
/// `TABLED_BLACK`; and Reinhard, worked out, a millionth.
fn slack(
    light: [f32; 3],
    shot: Option<&ShotCurve>,
    curve: Option<&SceneCurve>,
    own: ToneCurve,
) -> Slack {
    let tabled = !matches!(own.fitted(1.0, None), Fit::Reinhard(_));
    if let Some(shot) = shot {
        Slack {
            relative: 2e-3,
            absolute: 4.0 * (2e-3 * 0.01 + faint(shot, light)),
        }
    } else if let Some(fitted) = curve.and_then(|curve| curve.fitted(REFERENCE_WHITE_NITS)) {
        Slack {
            relative: 1e-4,
            absolute: 1e-6 + fitted.table_off_by(1.0),
        }
    } else if tabled {
        Slack {
            relative: 0.0,
            absolute: TABLED_BLACK,
        }
    } else {
        Slack {
            relative: 0.0,
            absolute: 1e-6,
        }
    }
}

/// What more a shot's table may be off by for BT.2020 `light`. A black
/// shot's curve climbs from black within a few of the table's steps, more
/// sharply than they follow: in a step it climbs over, the table may be
/// off by as much as it climbs there. And light the curve gives little
/// more than its black came from light too faint for the tables to tell
/// its channels' shares apart: each channel may be off by as much as that
/// light.
fn faint(shot: &ShotCurve, light: [f32; 3]) -> f32 {
    let brightest = crate::bt2020_to_bt709(light)
        .into_iter()
        .fold(0.0, f32::max);
    let fitted = shot.fitted(GRADED_WHITE_NITS, Primaries::Bt709);
    let steps = TABLE_STEPS as f32;
    let mut faint = 0.0;
    let [darkest, brightest_in_shot] = fitted.shape.ends();
    if (brightest_in_shot - darkest) * steps <= 4.0 {
        let step = (nits_to_pq(brightest * REFERENCE_WHITE_NITS) * steps)
            .floor()
            .min(steps - 1.0);
        let at = |step: f32| fitted.light(pq_to_nits(step / steps) / REFERENCE_WHITE_NITS);
        faint += (at(step + 1.0) - at(step)).abs();
    }
    let lit = fitted.light(brightest);
    if lit <= 2.0 * fitted.light(0.0) {
        faint += lit;
    }
    faint
}

/// Light worked out exactly, in BT.709: by Dolby Vision's `shot` curve,
/// where there's one; else fitted under SDR white by HDR10+'s `curve` for
/// its scene, where there's one and the scene doesn't fit, or else by the
/// `own` curve to the video's `peak`.
fn fitted_by(
    light: [f32; 3],
    peak: Option<f32>,
    curve: Option<&SceneCurve>,
    shot: Option<&ShotCurve>,
    own: ToneCurve,
) -> [f32; 3] {
    if let Some(shot) = shot {
        let rgb = crate::bt2020_to_bt709(light);
        let brightest = rgb[0].max(rgb[1]).max(rgb[2]);
        if brightest <= 0.0 {
            return rgb;
        }
        let fitted = shot.fitted(GRADED_WHITE_NITS, Primaries::Bt709);
        let lit = fitted.light(brightest);
        let [.., chroma, saturation] = fitted.trims;
        let rgb = rgb.map(|c| c * lit / brightest);
        let rgb = saturated(rgb, chroma, saturation, fitted.peak_light);
        return six_vectored(rgb, fitted.vectors, fitted.white, fitted.peak_light);
    }
    let fitted = curve.and_then(|curve| {
        let peak = curve.peak / REFERENCE_WHITE_NITS;
        Some((curve.fitted(REFERENCE_WHITE_NITS)?, peak))
    });
    let Some((fitted, peak)) = fitted else {
        let rgb = crate::bt2020_to_bt709(light);
        let brightest = rgb[0].max(rgb[1]).max(rgb[2]);
        if brightest <= 0.0 {
            return rgb;
        }
        let fitted = match own.fitted(1.0, peak) {
            Fit::Reinhard(knee) => {
                let peak = peak.map(|nits| nits / REFERENCE_WHITE_NITS);
                crate::reinhard(brightest, knee, 1.0, peak)
            }
            Fit::Bt2390(fit) => fit.light(brightest),
            Fit::Shot(fit) => fit.light(brightest),
        };
        return rgb.map(|c| c * fitted / brightest);
    };
    let rgb = crate::bt2020_to_bt709(light);
    let brightest = rgb[0].max(rgb[1]).max(rgb[2]);
    if brightest <= 0.0 {
        return rgb;
    }
    rgb.map(|c| c * fitted.at(brightest / peak) / brightest)
}

#[hegel::test]
fn a_row_comes_out_as_its_curves_work_out(tc: TestCase) {
    let (transfer, peak, curve) = (transfer(&tc), peak(&tc), scene_curve(&tc));
    let (shot, own) = (shot_curve(&tc), tone_curve(&tc));
    let gamma = tc.draw(gs::floats::<f32>().min_value(0.5).max_value(2.0));
    let pixels = tc.draw(gs::vecs(gs::arrays::<_, _, 3>(gs::integers::<u16>())).max_size(40));
    let primaries = tc.draw(gs::sampled_from(PRIMARIES.to_vec()));
    let mut mapper = ToneMapper::new(transfer);
    mapper.set_primaries(primaries);
    // In either order, its peak and its own curve.
    if tc.draw(gs::booleans()) {
        mapper.set_peak(peak);
        mapper.set_tone_curve(own);
    } else {
        mapper.set_tone_curve(own);
        mapper.set_peak(peak);
    }
    mapper.set_curve(curve.as_ref());
    mapper.set_shot_curve(shot.as_ref());
    mapper.set_gamma(gamma);
    let rgb48: Vec<u8> = pixels
        .iter()
        .flatten()
        .flat_map(|c| c.to_le_bytes())
        .collect();
    // A pixel more than there are, which stays as it was.
    let mut bgra = vec![7; (pixels.len() + 1) * 4];
    mapper.row(0, &rgb48, &mut bgra);
    for (&rgb, out) in pixels.iter().zip(bgra.chunks(4)) {
        let signal = rgb.map(|c| f32::from(c) / 65535.0);
        let nits = match transfer {
            Transfer::Pq => signal.map(pq_to_nits),
            Transfer::Hlg => crate::hlg_scene_to_nits(signal.map(crate::hlg_to_scene)),
        };
        let own_light = light_of(nits, primaries);
        let [r, g, b] = fitted_by(own_light, peak, curve.as_ref(), shot.as_ref(), own);
        let light = [b, g, r];
        assert!(
            encodes(
                &mapper,
                light,
                out,
                slack(own_light, shot.as_ref(), curve.as_ref(), own)
            ),
            "{transfer:?} {primaries:?} {rgb:?} of {peak:?}, {curve:?}, {shot:?}, {own:?} at gamma {gamma}: \
             {out:?}, not {light:?}"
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
    let (peak, shot) = (peak(&tc), shot_curve(&tc));
    let pixels = tc.draw(gs::vecs(gs::arrays::<_, _, 3>(gs::integers::<u16>())).max_size(40));
    let mut mapper = ToneMapper::new(Transfer::Pq);
    mapper.set_peak(peak);
    mapper.set_shot_curve(shot.as_ref());
    let plane = |c: usize| -> Vec<u8> { pixels.iter().flat_map(|p| p[c].to_le_bytes()).collect() };
    let planes = [plane(0), plane(1), plane(2)];
    let mut bgra = vec![7; (pixels.len() + 1) * 4];
    mapper.reshaped_row(
        &reshaping,
        0,
        planes.each_ref().map(Vec::as_slice),
        &mut bgra,
    );
    for (&codes, out) in pixels.iter().zip(bgra.chunks(4)) {
        let samples = codes.map(|c| f32::from(c) / 65536.0);
        let nits = reshaping.lms_to_rgb(reshaping.lms_signal(samples).map(pq_to_nits));
        let [r, g, b] = fitted_by(
            nits.map(|nits| nits / REFERENCE_WHITE_NITS),
            peak,
            None,
            shot.as_ref(),
            ToneCurve::Reinhard,
        );
        let light = [b, g, r];
        assert!(
            encodes(
                &mapper,
                light,
                out,
                slack(
                    nits.map(|nits| nits / REFERENCE_WHITE_NITS),
                    shot.as_ref(),
                    None,
                    ToneCurve::Reinhard
                )
            ),
            "{codes:?} of {peak:?}, {shot:?}: {out:?}, not {light:?}"
        );
    }
    assert_eq!(&bgra[pixels.len() * 4..], &[7; 4]);
}

/// A TV's SDR is coded for BT.1886: black and white at the ends, and
/// light between at its power of 1 / 2.4.
#[test]
fn codes_light_for_a_tv_by_bt1886() {
    let mapper = TvMapper::new();
    assert_eq!((mapper.encode[0], mapper.encode[ENCODE_STEPS]), (0, 65535));
    let grey = mapper.encode[(0.18 * ENCODE_STEPS as f32).round() as usize];
    let exact = 0.18f32.powf(1.0 / 2.4) * 65535.0;
    assert!(
        (f32::from(grey) - exact).abs() <= 2.0,
        "{grey}, not {exact}"
    );
}

/// Whether `rgb48` is `light` encoded by `mapper`'s table, within a
/// thousandth of the light, `slack`, and a code.
fn tv_encodes(mapper: &TvMapper, light: [f32; 3], rgb48: &[u8], slack: Slack) -> bool {
    let at = |c: f32| ((c.clamp(0.0, 1.0) * ENCODE_STEPS as f32 + 0.5) as usize).min(ENCODE_STEPS);
    let (low, high) = slack.around();
    let near = |c: f32, got: u16| {
        let samples = &mapper.encode[at(low(c))..=at(high(c))];
        let (low, high) = (samples.iter().min().unwrap(), samples.iter().max().unwrap());
        (low.saturating_sub(1)..=high.saturating_add(1)).contains(&got)
    };
    let samples = rgb48
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&sample| u16::from_le_bytes(sample));
    light.iter().zip(samples).all(|(&c, got)| near(c, got))
}

/// `pixels` as RGB48LE.
fn rgb48(pixels: &[[u16; 3]]) -> Vec<u8> {
    pixels
        .iter()
        .flatten()
        .flat_map(|c| c.to_le_bytes())
        .collect()
}

#[hegel::test]
fn a_tv_row_comes_out_in_place_as_its_curves_work_out(tc: TestCase) {
    let (transfer, peak, curve) = (transfer(&tc), peak(&tc), scene_curve(&tc));
    let (shot, own) = (shot_curve(&tc), tone_curve(&tc));
    let pixels = tc.draw(gs::vecs(gs::arrays::<_, _, 3>(gs::integers::<u16>())).max_size(40));
    let primaries = tc.draw(gs::sampled_from(PRIMARIES.to_vec()));
    let mut mapper = TvMapper::new();
    mapper.set_primaries(primaries);
    mapper.set_tone_curve(own);
    mapper.set_peak(peak);
    mapper.set_curve(curve.as_ref());
    mapper.set_shot_curve(shot.as_ref());
    let mut row = rgb48(&pixels);
    // Half a pixel over, which stays as it was.
    row.extend([7; 3]);
    mapper.row(transfer, 0, &mut row);
    for (&rgb, out) in pixels.iter().zip(row.chunks(6)) {
        let signal = rgb.map(|c| f32::from(c) / 65535.0);
        let nits = match transfer {
            Transfer::Pq => signal.map(pq_to_nits),
            Transfer::Hlg => crate::hlg_scene_to_nits(signal.map(crate::hlg_to_scene)),
        };
        let own_light = light_of(nits, primaries);
        let light = fitted_by(own_light, peak, curve.as_ref(), shot.as_ref(), own);
        assert!(
            tv_encodes(
                &mapper,
                light,
                out,
                slack(own_light, shot.as_ref(), curve.as_ref(), own)
            ),
            "{transfer:?} {primaries:?} {rgb:?} of {peak:?}, {curve:?}, {shot:?}, {own:?}: {out:?}, \
             not {light:?}"
        );
    }
    assert_eq!(&row[pixels.len() * 6..], &[7; 3]);
}

/// Dolby Vision's reshaping, either kind, and `pixels`' codes as its three
/// planes.
fn reshaped_planes(tc: &TestCase, pixels: &[[u16; 3]]) -> (Reshaping, [Vec<u8>; 3]) {
    let reshaping = if tc.draw(gs::booleans()) {
        testing::reshaping()
    } else {
        testing::streamed_reshaping()
    };
    let plane = |c: usize| -> Vec<u8> { pixels.iter().flat_map(|p| p[c].to_le_bytes()).collect() };
    (reshaping, [plane(0), plane(1), plane(2)])
}

/// The nits Dolby Vision's `codes` reshape into, worked out exactly.
fn reshaped_nits(reshaping: &Reshaping, codes: [u16; 3]) -> [f32; 3] {
    let samples = codes.map(|c| f32::from(c) / 65536.0);
    reshaping.lms_to_rgb(reshaping.lms_signal(samples).map(pq_to_nits))
}

/// Within three ten-thousandths of SDR white, as a screen's row is within
/// a byte: IPT's red, green and blue are its channels taken from each
/// other, which near black leaves more of the tables' error, and BT.1886's
/// steps are steep there.
#[hegel::test]
fn a_reshaped_tv_row_comes_out_as_its_curves_work_out(tc: TestCase) {
    let (peak, shot) = (peak(&tc), shot_curve(&tc));
    let pixels = tc.draw(gs::vecs(gs::arrays::<_, _, 3>(gs::integers::<u16>())).max_size(40));
    let (reshaping, planes) = reshaped_planes(&tc, &pixels);
    let mut mapper = TvMapper::new();
    mapper.set_peak(peak);
    mapper.set_shot_curve(shot.as_ref());
    // A pixel more than there are, which stays as it was.
    let mut row = vec![7; (pixels.len() + 1) * 6];
    mapper.reshaped_row(
        &reshaping,
        0,
        planes.each_ref().map(Vec::as_slice),
        &mut row,
    );
    for (&codes, out) in pixels.iter().zip(row.chunks(6)) {
        let nits = reshaped_nits(&reshaping, codes);
        let light = fitted_by(
            nits.map(|nits| nits / REFERENCE_WHITE_NITS),
            peak,
            None,
            shot.as_ref(),
            ToneCurve::Reinhard,
        );
        assert!(
            tv_encodes(&mapper, light, out, {
                let slack = slack(
                    nits.map(|nits| nits / REFERENCE_WHITE_NITS),
                    shot.as_ref(),
                    None,
                    ToneCurve::Reinhard,
                );
                Slack {
                    absolute: slack.absolute.max(3e-4),
                    ..slack
                }
            }),
            "{codes:?} of {peak:?}, {shot:?}: {out:?}, not {light:?}"
        );
    }
    assert_eq!(&row[pixels.len() * 6..], &[7; 6]);
}

/// Reshaped into HDR10, Dolby Vision's light is coded in PQ as it was
/// mastered: within a tenth of a 10-bit code of its curves worked out
/// exactly, or a thousandth of the light of its brightest IPT channel,
/// which its red, green and blue are taken from each other of, the
/// tables' error and all.
#[hegel::test]
fn a_reshaped_hdr10_row_comes_out_in_pq_as_its_curves_work_out(tc: TestCase) {
    let pixels = tc.draw(gs::vecs(gs::arrays::<_, _, 3>(gs::integers::<u16>())).max_size(40));
    let (reshaping, planes) = reshaped_planes(&tc, &pixels);
    let mapper = TvMapper::new();
    let mut row = vec![7; (pixels.len() + 1) * 6];
    mapper.reshaped_hdr10_row(&reshaping, planes.each_ref().map(Vec::as_slice), &mut row);
    for (&codes, out) in pixels.iter().zip(row.chunks(6)) {
        let samples = codes.map(|c| f32::from(c) / 65536.0);
        let lms = reshaping.lms_signal(samples).map(pq_to_nits);
        let brightest = lms.into_iter().fold(0.0, f32::max);
        let nits = reshaping
            .lms_to_rgb(lms)
            .map(|nits| nits.clamp(0.0, crate::PQ_PEAK_NITS));
        let got = out
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&code| f32::from(u16::from_le_bytes(code)) / 65535.0);
        for (got, nits) in got.zip(nits) {
            assert!(
                (got - nits_to_pq(nits)).abs() < 0.1 / 1023.0
                    || (pq_to_nits(got) - nits).abs() <= brightest / 1000.0,
                "{codes:?}: {got}, not {} ({nits} nits of {brightest})",
                nits_to_pq(nits)
            );
        }
    }
    assert_eq!(&row[pixels.len() * 6..], &[7; 6]);
}

/// A shot whose trim for 100 nits keeps tone detail of `code`, fitting a
/// 1,000-nit master's highlights down.
fn detailed_shot(code: u16) -> ShotCurve {
    let trim = Trim {
        tone_detail: code,
        ..Trim::new(2081, [2048; 5])
    };
    ShotCurve::new([0, 1229, 3079], [2048; 3], 3079, &[trim])
}

/// PQ signals as 16-bit codes.
fn pq_code(signal: f32) -> u16 {
    (signal * 65535.0).round() as u16
}

/// A `width` x `height` picture of greys, `signal(x, y)` each, as rows of
/// RGB48LE.
fn greys(width: usize, height: usize, signal: impl Fn(usize, usize) -> f32) -> Vec<Vec<u8>> {
    (0..height)
        .map(|y| {
            rgb48(
                &(0..width)
                    .map(|x| [pq_code(signal(x, y)); 3])
                    .collect::<Vec<_>>(),
            )
        })
        .collect()
}

/// Fine stripes in a shot's highlights, which its fitting flattens.
fn stripes(x: usize, y: usize) -> f32 {
    if (x + y).is_multiple_of(2) {
        0.60
    } else {
        0.66
    }
}

/// `picture`'s rows fitted by `mapper` with `shot`'s curve, its tone detail
/// readied first where `ready` says.
fn fitted_rows(
    mapper: &mut ToneMapper,
    shot: &ShotCurve,
    picture: &[Vec<u8>],
    ready: bool,
) -> Vec<Vec<u8>> {
    mapper.set_shot_curve(Some(shot));
    let width = picture[0].len() / 6;
    if ready {
        mapper.ready_detail(width, picture.len(), |y| &picture[y]);
    }
    (picture.iter().enumerate())
        .map(|(y, row)| {
            let mut bgra = vec![0; width * 4];
            mapper.row(y, row, &mut bgra);
            bgra
        })
        .collect()
}

/// The green of the pixel at `(x, y)` of BGRA rows.
fn green(rows: &[Vec<u8>], x: usize, y: usize) -> i32 {
    i32::from(rows[y][x * 4 + 1])
}

#[test]
fn tone_detail_adds_back_the_contrast_a_shots_fitting_flattens_as_far_as_it_says() {
    let picture = greys(32, 16, stripes);
    let mut mapper = ToneMapper::new(Transfer::Pq);
    let contrast = |rows: &[Vec<u8>]| green(rows, 16, 8) - green(rows, 17, 8);
    let flat = contrast(&fitted_rows(&mut mapper, &detailed_shot(0), &picture, true));
    let half = contrast(&fitted_rows(
        &mut mapper,
        &detailed_shot(2048),
        &picture,
        true,
    ));
    let all = contrast(&fitted_rows(
        &mut mapper,
        &detailed_shot(4095),
        &picture,
        true,
    ));
    assert!(flat < 0, "the brighter stripe is the brighter: {flat}");
    assert!(all < half && half < flat, "{flat}, {half}, {all}");
    // Each pixel as the shot's fitted curve gives it, with the blur and the
    // share kept that its picture's detail gives there.
    let shot = detailed_shot(4095);
    let rows = fitted_rows(&mut mapper, &shot, &picture, true);
    let fitted = shot.fitted(GRADED_WHITE_NITS, Primaries::Bt709);
    for (x, y) in [(16, 8), (17, 8), (0, 0), (31, 15), (5, 0)] {
        let detail = mapper.detail.rows(y).expect("readied").at(x);
        let signal = f32::from(pq_code(stripes(x, y))) / 65535.0;
        let light = pq_to_nits(signal) / REFERENCE_WHITE_NITS;
        let lit = fitted.detailed_light(light, detail);
        let slack = Slack {
            relative: 2e-3,
            absolute: 1e-4,
        };
        let out = &rows[y][x * 4..][..4];
        assert!(
            encodes(&mapper, [lit; 3], out, slack),
            "({x}, {y}): {out:?}, not {lit} by {detail:?}"
        );
    }
}

#[test]
fn a_flat_picture_fits_alike_with_tone_detail_and_without() {
    let picture = greys(24, 10, |_, _| 0.63);
    let mut mapper = ToneMapper::new(Transfer::Pq);
    let shot = detailed_shot(4095);
    let with = fitted_rows(&mut mapper, &shot, &picture, true);
    let without = fitted_rows(&mut mapper, &shot, &picture, false);
    for (a, b) in with.iter().flatten().zip(without.iter().flatten()) {
        assert!(a.abs_diff(*b) <= 1, "{a} and {b}");
    }
}

#[test]
fn rows_get_no_tone_detail_unreadied_for_their_picture_or_without_any() {
    let picture = greys(32, 16, stripes);
    let mut mapper = ToneMapper::new(Transfer::Pq);
    let shot = detailed_shot(4095);
    let none = fitted_rows(&mut mapper, &shot, &picture, false);
    let readied = fitted_rows(&mut mapper, &shot, &picture, true);
    assert_ne!(readied, none);
    // The next picture's shot set, its detail not yet readied: the rows
    // get none of the last picture's.
    mapper.set_shot_curve(Some(&shot));
    let mut bgra = vec![0; 32 * 4];
    mapper.row(8, &picture[8], &mut bgra);
    assert_eq!(bgra, none[8]);
    // A shot without tone detail: readied or not, alike.
    let bare = detailed_shot(0);
    assert_eq!(
        fitted_rows(&mut mapper, &bare, &picture, true),
        fitted_rows(&mut mapper, &bare, &picture, false)
    );
    // No shot: alike too.
    mapper.set_shot_curve(None);
    mapper.ready_detail(32, 16, |y| &picture[y]);
    mapper.row(8, &picture[8], &mut bgra);
    let mut unreadied = ToneMapper::new(Transfer::Pq);
    unreadied.set_shot_curve(None);
    let mut plain = vec![0; 32 * 4];
    unreadied.row(8, &picture[8], &mut plain);
    assert_eq!(bgra, plain);
}

#[test]
fn a_tv_and_reshaped_rows_get_tone_detail_too() {
    let (width, height) = (32, 16);
    let shot = detailed_shot(4095);
    let picture = greys(width, height, stripes);
    // A TV's rows, in place.
    let tv_rows = |ready: bool| {
        let mut mapper = TvMapper::new();
        mapper.set_shot_curve(Some(&shot));
        if ready {
            mapper.ready_detail(Transfer::Pq, width, height, |y| &picture[y]);
        }
        let mut rows = picture.clone();
        for (y, row) in rows.iter_mut().enumerate() {
            mapper.row(Transfer::Pq, y, row);
        }
        rows
    };
    let green48 = |rows: &[Vec<u8>], x: usize| {
        i32::from(u16::from_le_bytes([rows[8][x * 6 + 2], rows[8][x * 6 + 3]]))
    };
    let tv_contrast = |rows: &[Vec<u8>]| green48(rows, 17) - green48(rows, 16);
    assert!(tv_contrast(&tv_rows(true)) > tv_contrast(&tv_rows(false)));
    // Dolby Vision's IPT, reshaped: luma whose PQ signal is the stripes'
    // (the second piece of its curve, x² / 2 + 1/4), chroma neutral.
    let reshaping = testing::reshaping();
    let code = |v: f32| ((v * 65536.0).round() as u16).to_le_bytes();
    let luma: Vec<Vec<u8>> = (0..height)
        .map(|y| {
            (0..width)
                .flat_map(|x| code(((stripes(x, y) - 0.25) * 2.0).sqrt()))
                .collect()
        })
        .collect();
    let chroma: Vec<u8> = (0..width).flat_map(|_| code(testing::NEUTRAL)).collect();
    let planes = |y: usize| [luma[y].as_slice(), &chroma, &chroma];
    let screen_rows = |ready: bool| {
        let mut mapper = ToneMapper::new(Transfer::Pq);
        mapper.set_shot_curve(Some(&shot));
        if ready {
            mapper.ready_reshaped_detail(&reshaping, width, height, planes);
        }
        (0..height)
            .map(|y| {
                let mut bgra = vec![0; width * 4];
                mapper.reshaped_row(&reshaping, y, planes(y), &mut bgra);
                bgra
            })
            .collect::<Vec<_>>()
    };
    let contrast = |rows: &[Vec<u8>]| green(rows, 17, 8) - green(rows, 16, 8);
    assert!(contrast(&screen_rows(true)) > contrast(&screen_rows(false)));
    let tv_reshaped = |ready: bool| {
        let mut mapper = TvMapper::new();
        mapper.set_shot_curve(Some(&shot));
        if ready {
            mapper.ready_reshaped_detail(&reshaping, width, height, planes);
        }
        (0..height)
            .map(|y| {
                let mut rgb48 = vec![0; width * 6];
                mapper.reshaped_row(&reshaping, y, planes(y), &mut rgb48);
                rgb48
            })
            .collect::<Vec<_>>()
    };
    assert!(tv_contrast(&tv_reshaped(true)) > tv_contrast(&tv_reshaped(false)));
}

/// Any picture, as small as a pixel, each of its pixels a grey: readied
/// with any shot's tone detail, each comes out as the shot's fitted curve
/// gives it with the blur and the share kept there.
#[hegel::test]
fn a_readied_pictures_pixels_come_out_as_their_detail_works_out(tc: TestCase) {
    let width = tc.draw(gs::integers::<usize>().min_value(1).max_value(24));
    let height = tc.draw(gs::integers::<usize>().min_value(1).max_value(8));
    let codes = tc.draw(
        gs::vecs(gs::integers::<u16>())
            .min_size(width * height)
            .max_size(width * height),
    );
    let code = tc.draw(gs::integers::<u16>().max_value(4095));
    let shot = detailed_shot(code);
    let picture: Vec<Vec<u8>> = codes
        .chunks(width)
        .map(|row| rgb48(&row.iter().map(|&c| [c; 3]).collect::<Vec<_>>()))
        .collect();
    let mut mapper = ToneMapper::new(Transfer::Pq);
    let rows = fitted_rows(&mut mapper, &shot, &picture, true);
    let fitted = shot.fitted(GRADED_WHITE_NITS, Primaries::Bt709);
    // A shot without tone detail readies none.
    assert_eq!(mapper.detail.rows(0).is_some(), code > 0);
    for (y, row) in rows.iter().enumerate() {
        for (x, out) in row.chunks(4).enumerate() {
            let detail = (mapper.detail.rows(y)).map_or([0.0; 2], |rows| rows.at(x));
            let light =
                pq_to_nits(f32::from(codes[y * width + x]) / 65535.0) / REFERENCE_WHITE_NITS;
            let lit = fitted.detailed_light(light, detail);
            let slack = Slack {
                relative: 2e-3,
                absolute: 4.0 * (2e-3 * 0.01 + faint(&shot, [light; 3])),
            };
            assert!(
                encodes(&mapper, [lit; 3], out, slack),
                "({x}, {y}) of {width} x {height}: {out:?}, not {lit} by {detail:?}"
            );
        }
    }
}
