use serde_json::json;

use super::super::tests::{gain_at, near};
use super::super::{BANDS, Bands, PresetFormat};
use super::*;

/// The gain of each of ten bands in decibels, an octave apart from 32 Hz.
const GAINS: [f64; BANDS] = [4.0, 2.0, 1.0, 0.0, -1.0, -2.0, 0.0, 2.0, 3.0, 3.0];

/// A band as EasyEffects writes it.
fn band(hertz: f64, gain: f64) -> Value {
    json!({
        "frequency": hertz,
        "gain": gain,
        "mode": "RLC (BT)",
        "mute": false,
        "q": 1.504_760_237_537_245,
        "slope": "x1",
        "solo": false,
        "type": "Bell",
    })
}

/// A channel with a band for each of `gains`.
fn channel(gains: [f64; BANDS]) -> Value {
    let hertz = [32.0, 64.0, 125.0, 250.0, 500.0, 1e3, 2e3, 4e3, 8e3, 16e3];
    let bands = gains.into_iter().zip(hertz).enumerate();
    bands
        .map(|(index, (gain, hertz))| (format!("band{index}"), band(hertz, gain)))
        .collect()
}

/// A preset with one equalizer, as EasyEffects writes it.
pub(in crate::preset_file) fn preset() -> Value {
    json!({"output": {
        "blocklist": [],
        "equalizer": {
            "balance": 0.0,
            "input-gain": -2.0,
            "left": channel(GAINS),
            "mode": "IIR",
            "num-bands": 10,
            "output-gain": 0.0,
            "right": channel(GAINS),
            "split-channels": false,
        },
        "plugins_order": ["equalizer"],
    }})
}

/// The preset with `value` at each of the `paths` in its equalizer.
fn with(paths: &[&str], value: &Value) -> Value {
    let mut preset = preset();
    for path in paths {
        let (parent, key) = path.rsplit_once('/').unwrap();
        let parent = format!("/output/equalizer{parent}");
        preset.pointer_mut(&parent).unwrap()[key] = value.clone();
    }
    preset
}

fn read_preset(preset: &Value) -> Result<Vec<Change>, PresetFileError> {
    let text = preset.to_string();
    assert_eq!(PresetFormat::of(text.as_bytes()), PresetFormat::EasyEffects);
    read(&text)
}

#[test]
fn a_preset_sounds_like_its_bands() {
    let changes = read_preset(&preset()).unwrap();
    assert_eq!(changes.len(), BANDS);
    let file = serde_json::to_vec_pretty(&preset()).unwrap();
    let bands = Bands::from_preset_file(&file).unwrap();
    // Its bands get wider with their gain, but not by much here.
    for (read, gain) in bands.gains().into_iter().zip(GAINS) {
        assert!(near(read.into(), gain, 0.3), "{bands:?}");
    }
}

/// The gain in decibels at `at` times the frequency of a filter, whose numbers
/// are `out` above and `over` below, for the powers 0, 1 and 2.
fn analog(out: [f64; 3], over: [f64; 3], at: f64) -> f64 {
    let power = |[zero, one, two]: [f64; 3]| (zero - two * at * at).powi(2) + (one * at).powi(2);
    10.0 * (power(out) / power(over)).log10()
}

/// The filters have the numbers that the equalizer of EasyEffects gives them.
#[test]
fn a_band_is_as_wide_as_in_easyeffects() {
    let hertz = 200.0;
    for (gain, q, steps) in [
        (12.0, 1.5, 1),
        (-20.5, 4.36, 1),
        (9.0, 0.0, 2),
        (6.0, 3.0, 4),
    ] {
        let each = f64::from(steps);
        let all = 10.0f64.powf(gain / 20.0);
        let bell = |at: f64| {
            let louder = all.powf(1.0 / each);
            let wide = 2.0 * (1.0 / louder + louder) / (1.0 + 2.0 * q / each);
            let (sin, cos) = louder.atan().sin_cos();
            each * analog([1.0, wide * sin, 1.0], [1.0, wide * cos, 1.0], at)
        };
        let shelf = |up: f64, at: f64| {
            let louder = all.powf(up / (4.0 * each));
            let wide = 2.0 / (1.0 + q);
            let (out, over) = ([louder, wide, 1.0 / louder], [1.0 / louder, wide, louder]);
            each * analog(out, over, at) + gain / 2.0
        };
        let mut band = band(hertz, gain);
        band["q"] = json!(q);
        band["slope"] = json!(format!("x{steps}"));
        for at in [0.2, 0.7, 1.0, 1.3, 5.0] {
            for (kind, wanted) in [
                (Kind::Peak, bell(at)),
                (Kind::LowShelf, shelf(1.0, at)),
                (Kind::HighShelf, shelf(-1.0, at)),
            ] {
                let filters = read_filters(kind, &band).unwrap();
                let changes: Vec<Change> = filters.map(Change::Filter).collect();
                let read = gain_at(&changes, at * hertz);
                let what = format!("{kind:?} {gain} dB, Q {q}, x{steps}, at {at}");
                assert!(near(read, wanted, 0.03), "{what}: {read} {wanted}");
            }
        }
    }
}

/// This mode is that of Equalizer APO, whose filters have the Q of the file
/// and one slope.
#[test]
fn a_band_of_equalizer_apo_keeps_its_q() {
    let mut band = band(1000.0, 6.0);
    band["mode"] = json!("APO (DR)");
    band["slope"] = json!("x3");
    let filters: Vec<Filter> = read_filters(Kind::HighShelf, &band).unwrap().collect();
    let [filter] = filters[..] else {
        panic!("{filters:?}");
    };
    assert_eq!(filter.width, Width::Q(1.504_760_237_537_245));
    assert_eq!((filter.hertz, filter.gain), (1000.0, 6.0));
}

/// The numbers of a preset, and what's true in it, as texts.
fn as_texts(value: &Value) -> Value {
    match value {
        Value::Object(fields) => (fields.iter())
            .map(|(key, value)| (key.clone(), as_texts(value)))
            .collect(),
        Value::Number(_) | Value::Bool(_) => json!(value.to_string()),
        other => other.clone(),
    }
}

#[test]
fn a_preset_of_pulseeffects_is_read_too() {
    let mut old = as_texts(&with(&["/state"], &json!(true)));
    assert_eq!(old["output"]["equalizer"]["num-bands"], "10");
    let same = read_preset(&preset());
    assert!(same.is_ok());
    assert_eq!(read_preset(&old), same);
    old["output"]["equalizer"]["state"] = json!("false");
    assert_eq!(read_preset(&old), Ok(vec![]));
}

/// The gain at 1 kHz, and at 32 Hz.
fn at_two(preset: &Value) -> [f64; 2] {
    let changes = read_preset(preset).unwrap();
    [1000.0, 32.0].map(|hertz| gain_at(&changes, hertz))
}

#[test]
fn a_band_that_isnt_heard_doesnt_count() {
    let whole = read_preset(&preset()).unwrap();
    let count = |preset: &Value| read_preset(preset).unwrap().len();
    for (path, value) in [
        ("/left/band5/mute", json!(true)),
        ("/left/band5/mute", json!("true")),
        ("/left/band5/type", json!("Off")),
    ] {
        let without = with(&[path], &value);
        assert_eq!(count(&without), whole.len() - 1, "{path}");
        assert!(at_two(&without)[0] > -0.5, "{path}");
    }
    // One alone is heard without the others, unless it's off itself.
    let alone = with(&["/left/band5/solo"], &json!(true));
    let [mid, low] = at_two(&alone);
    assert!(near(mid, -2.0, 0.01) && near(low, 0.0, 0.01), "{mid} {low}");
    let mut none = alone.clone();
    none["output"]["equalizer"]["left"]["band5"]["mute"] = json!(true);
    assert_eq!(count(&none), 0);
    assert_eq!(count(&with(&["/num-bands"], &json!(3))), 3);
    // Without a count, all that are there.
    assert_eq!(count(&with(&["/num-bands"], &Value::Null)), BANDS);
    for odd in [json!(1e300), json!("99999999999999999999")] {
        assert_eq!(count(&with(&["/num-bands"], &odd)), BANDS);
    }
}

#[test]
fn the_right_channel_counts_only_if_its_split() {
    let other = with(&["/right/band0/gain"], &json!(-9.0));
    let same = read_preset(&preset());
    assert_eq!(read_preset(&other), same);
    let mut split = other;
    split["output"]["equalizer"]["split-channels"] = json!(true);
    assert_eq!(read_preset(&split), Err(PresetFileError::Channels));
    let alike = with(&["/split-channels"], &json!(true));
    assert_eq!(read_preset(&alike), same);
}

#[test]
fn an_equalizer_for_what_plays_goes_before_one_for_a_microphone() {
    let quieter = with(&["/left/band5/gain"], &json!(-12.0));
    let mut both = preset();
    both["input"] = quieter["output"].clone();
    assert_eq!(read_preset(&both), read_preset(&preset()));
    let microphone = json!({"input": quieter["output"], "output": {"limiter#0": {}}});
    assert_eq!(read_preset(&microphone), read_preset(&quieter));
}

#[test]
fn all_equalizers_that_are_on_add_up() {
    let equalizer = &preset()["output"]["equalizer"];
    let off = &with(&["/bypass"], &json!(true))["output"]["equalizer"];
    let one = at_two(&preset());
    let two = json!({"output": {
        "equalizer#0": equalizer, "equalizer#1": equalizer, "equalizer#2": off,
        "equalizers": equalizer, "convolver#0": {"bypass": false},
    }});
    let [mid, low] = at_two(&two);
    assert!(near(mid, 2.0 * one[0], 1e-9), "{mid} {one:?}");
    assert!(near(low, 2.0 * one[1], 1e-9), "{low} {one:?}");
}

#[test]
fn a_preset_that_cant_be_read_says_why() {
    let why = |preset: &Value| Bands::from_preset_file(preset.to_string().as_bytes()).unwrap_err();
    for nothing in [
        json!({}),
        json!({"max_volume": 1.0}),
        json!({"output": []}),
        json!({"output": {"equalizer#0": 3}}),
        json!({"output": {"equalizer#0": {"left": "band0"}}}),
        with(&["/bypass"], &json!(true)),
        with(&["/num-bands"], &json!(-1)),
    ] {
        assert_eq!(why(&nothing), PresetFileError::Nothing, "{nothing}");
    }
    for (key, value) in [
        ("frequency", Value::Null),
        ("gain", json!("loud")),
        ("gain", json!("nan")),
        ("q", json!([1])),
        ("slope", json!("x0")),
        ("slope", json!("x5")),
        ("slope", json!("x-1")),
    ] {
        let odd = with(&[&format!("/left/band7/{key}")], &value);
        let band = PresetFileError::Band("band7".to_owned());
        assert_eq!(why(&odd), band, "{key}: {value}");
    }
    let kind = |kind: &str| with(&["/left/band2/type"], &json!(kind));
    for other in ["Hi-pass", "Notch", ""] {
        let filter = PresetFileError::Filter(other.to_owned());
        assert_eq!(why(&kind(other)), filter);
    }
    let text = preset().to_string();
    for damaged in [
        &text[..text.len() - 1],
        "{",
        "{]",
        &"{\"a\":".repeat(100_000),
    ] {
        let read = Bands::from_preset_file(damaged.as_bytes());
        assert_eq!(read, Err(PresetFileError::Damaged));
    }
}
