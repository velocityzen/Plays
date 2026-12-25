use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// The rates outputs play at.
const RATES: [u32; 6] = [22_050, 44_100, 48_000, 88_200, 96_000, 192_000];

/// `count` frames of a sine of `pitch`, `loud`, at `rate`, both channels
/// alike.
fn sine(pitch: f32, loud: f32, rate: u32, count: usize) -> Vec<f32> {
    let turn = |at: usize| (f64::from(pitch) * at as f64 / f64::from(rate)).fract() as f32;
    (0..count)
        .flat_map(|at| [loud * (TAU * turn(at)).sin(); SOURCE_CHANNELS])
        .collect()
}

/// The bands of `played`, all heard already, at `rate`.
fn bands_of(played: &[f32], rate: u32) -> [f32; BANDS] {
    let heard = Heard::default();
    heard.keep(played);
    Spectrum::default().bands(&heard, rate, 1.)
}

/// The band that's the loudest.
fn loudest(bands: &[f32; BANDS]) -> usize {
    let at = bands.iter().enumerate();
    at.max_by(|(_, one), (_, other)| one.total_cmp(other))
        .unwrap()
        .0
}

/// A sine moves the band its pitch is in the most, whatever the rate, and
/// the ones far from it not at all.
#[hegel::test]
fn a_sine_shows_in_the_band_of_its_pitch(tc: TestCase) {
    let band = tc.draw(gs::integers::<usize>().max_value(BANDS - 1));
    let rate = tc.draw(gs::sampled_from(RATES.to_vec()));
    if pitch(band as f32 + 0.5) > rate as f32 / 2. {
        return;
    }
    // A sixteenth of the top, so that no band is as loud as it can get.
    let bands = bands_of(&sine(pitch(band as f32), 1. / 16., rate, KEPT), rate);
    // The lowest are closer together than a look can tell apart.
    let found = loudest(&bands);
    assert!(
        found.abs_diff(band) <= if band < 6 { 2 } else { 0 },
        "{found}, not {band}: {bands:?}"
    );
    for (at, &loud) in bands.iter().enumerate() {
        if at.abs_diff(band) > 10 {
            assert!(loud < 0.05, "band {at} of a sine in {band}: {loud}");
        }
    }
}

/// Whatever was played, each band is from 0 to 1.
#[hegel::test]
fn any_sound_makes_bands_from_0_to_1(tc: TestCase) {
    let samples = tc.draw(gs::vecs(gs::floats::<f32>()).max_size(64));
    let volume = tc.draw(gs::floats::<f32>().min_value(0.).max_value(1.));
    let rate = tc.draw(gs::sampled_from(RATES.to_vec()));
    let latency = tc.draw(gs::floats::<f64>());
    let heard = Heard::default();
    heard.heard_in(latency, rate);
    for _ in 0..=LOOK / samples.len().max(1) {
        heard.keep(&samples);
    }
    let bands = Spectrum::default().bands(&heard, rate, volume);
    assert!(
        bands.iter().all(|band| (0. ..=1.).contains(band)),
        "{bands:?}"
    );
}

/// A fast transform makes what adding up each sine by itself does.
#[hegel::test]
fn a_transform_is_what_its_samples_add_up_to(tc: TestCase) {
    let count = 1 << tc.draw(gs::integers::<usize>().max_value(6));
    let sample = gs::floats::<f32>().min_value(-1.).max_value(1.);
    let samples = tc.draw(gs::vecs(sample).min_size(count).max_size(count));
    let turn = |at: usize| TAU * at as f32 / count as f32;
    let turns: Vec<_> = (0..count / 2)
        .map(|at| [turn(at).cos(), -turn(at).sin()])
        .collect();
    let mut parts: Vec<_> = samples.iter().map(|&sample| [sample, 0.]).collect();
    transform(&mut parts, &turns);
    for (at, [re, im]) in parts.into_iter().enumerate() {
        let [mut wanted_re, mut wanted_im] = [0.; 2];
        for (k, sample) in samples.iter().enumerate() {
            let (sin, cos) = turn(at * k % count).sin_cos();
            wanted_re += sample * cos;
            wanted_im -= sample * sin;
        }
        let off = (re - wanted_re).abs().max((im - wanted_im).abs());
        assert!(off < 1e-3, "{at} of {count}: {off}");
    }
}

#[test]
fn silence_and_nothing_played_yet_move_no_band() {
    assert_eq!(bands_of(&[], 48_000), [0.; BANDS]);
    assert_eq!(bands_of(&[0.; 2 * KEPT], 48_000), [0.; BANDS]);
}

#[test]
fn a_quieter_sound_moves_its_band_less_and_a_muted_one_none() {
    let heard = Heard::default();
    heard.keep(&sine(1000., 0.1, 48_000, KEPT));
    let mut spectrum = Spectrum::default();
    let [full, half, muted] = [1., 0.5, 0.].map(|volume| spectrum.bands(&heard, 48_000, volume));
    let band = loudest(&full);
    assert!(
        full[band] > half[band] && half[band] > 0.,
        "{} {}",
        full[band],
        half[band]
    );
    assert_eq!(muted, [0.; BANDS]);
}

/// Sound shows once it's heard, not as it's played: what an output holds
/// for a while, as wireless headphones do, is yet to show.
#[test]
fn what_is_on_its_way_to_be_heard_is_yet_to_show() {
    let heard = Heard::default();
    heard.heard_in(0.2, 48_000);
    heard.keep(&sine(1000., 0.1, 48_000, 9600));
    let mut spectrum = Spectrum::default();
    assert_eq!(spectrum.bands(&heard, 48_000, 1.), [0.; BANDS]);
    // The sine comes out as silence goes in, and then the silence does.
    heard.keep(&[0.; 9600 * SOURCE_CHANNELS]);
    assert!(
        spectrum
            .bands(&heard, 48_000, 1.)
            .iter()
            .any(|&band| band > 0.3)
    );
    heard.keep(&[0.; 9600 * SOURCE_CHANNELS]);
    assert_eq!(spectrum.bands(&heard, 48_000, 1.), [0.; BANDS]);
}

/// With more on its way than is kept, it shows the oldest there is.
#[test]
fn sound_too_long_on_its_way_shows_as_late_as_it_can() {
    let heard = Heard::default();
    heard.heard_in(60., 192_000);
    heard.keep(&sine(1000., 0.1, 192_000, KEPT));
    let bands = Spectrum::default().bands(&heard, 192_000, 1.);
    assert!(bands.iter().any(|&band| band > 0.3), "{bands:?}");
}
