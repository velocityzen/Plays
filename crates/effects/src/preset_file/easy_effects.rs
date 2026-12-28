//! The JSON files of EasyEffects.
//!
//! A file has the effects for what plays, `output`, and for what a microphone
//! hears, `input`. Each of them can have equalizers, each with up to 32 bands
//! for the left channel and for the right one. The older PulseEffects wrote
//! each number and each `true` as a text.

use serde_json::Value;

use super::{
    Change, FREQUENCIES, Filter, Kind, MAX_GAIN, PresetFileError, QS, Width, clamped, unknown,
};

/// The most bands that an equalizer has.
const MAX_BANDS: usize = 32;
/// The most filters that a band is.
const MAX_STEPS: u32 = 4;

/// What the equalizers in `text` do to the sound: those for what plays, or
/// else those for a microphone.
pub(super) fn read(text: &str) -> Result<Vec<Change>, PresetFileError> {
    let preset: Value = serde_json::from_str(text).map_err(|_| PresetFileError::Damaged)?;
    let mut changes = Vec::new();
    for effects in [&preset["output"], &preset["input"]] {
        for (name, effect) in effects.as_object().into_iter().flatten() {
            // The second of two is `equalizer#1`.
            if name.split('#').next() == Some("equalizer") && is_on(effect) {
                changes.extend(read_equalizer(effect)?);
            }
        }
        if !changes.is_empty() {
            break;
        }
    }
    Ok(changes)
}

/// Whether `equalizer` changes the sound. PulseEffects has a `state` for that.
fn is_on(equalizer: &Value) -> bool {
    flag(&equalizer["bypass"]) != Some(true) && flag(&equalizer["state"]) != Some(false)
}

/// The filters of `equalizer`.
fn read_equalizer(equalizer: &Value) -> Result<Vec<Change>, PresetFileError> {
    let count = number(&equalizer["num-bands"]).map_or(MAX_BANDS, |count| count as usize);
    let count = count.min(MAX_BANDS);
    let left = read_channel(&equalizer["left"], count)?;
    // If they aren't split, the left one is for both.
    if flag(&equalizer["split-channels"]) == Some(true)
        && read_channel(&equalizer["right"], count)? != left
    {
        return Err(PresetFileError::Channels);
    }
    Ok(left)
}

/// The filters of the first `count` bands of `channel`.
fn read_channel(channel: &Value, count: usize) -> Result<Vec<Change>, PresetFileError> {
    let bands: Vec<(String, &Value)> = (0..count)
        .map(|index| format!("band{index}"))
        .filter_map(|name| channel.get(&name).map(|band| (name, band)))
        .collect();
    let is_set = |band: &Value, key: &str| flag(&band[key]) == Some(true);
    let has_solo = bands.iter().any(|(_, band)| is_set(band, "solo"));
    let mut changes = Vec::new();
    for (name, band) in bands {
        if is_set(band, "mute") || (has_solo && !is_set(band, "solo")) {
            continue;
        }
        let kind = match band["type"].as_str().unwrap_or_default() {
            "Off" => continue,
            "Bell" => Kind::Peak,
            "Lo-shelf" => Kind::LowShelf,
            "Hi-shelf" => Kind::HighShelf,
            other => return Err(unknown(other)),
        };
        let filters = read_filters(kind, band).ok_or(PresetFileError::Band(name))?;
        changes.extend(filters.map(Change::Filter));
    }
    Ok(changes)
}

/// The filters of the `kind` that `band` is. Together, they have its gain.
///
/// Only the mode `APO (DR)` has the Q of the cookbook. The others count it in
/// their own way, those of the type RLC as `rlc_q` does. The types BWC and LRX
/// are close to that.
fn read_filters(kind: Kind, band: &Value) -> Option<impl Iterator<Item = Filter>> {
    let hertz = clamped(number(&band["frequency"])?, &FREQUENCIES);
    let gain = number(&band["gain"])?.clamp(-MAX_GAIN, MAX_GAIN);
    let q = number(&band["q"])?;
    let is_apo = band["mode"].as_str() == Some("APO (DR)");
    let steps = match band["slope"]
        .as_str()
        .and_then(|slope| slope.strip_prefix('x'))
    {
        Some(steps) if !is_apo => steps.parse().ok()?,
        _ => 1,
    };
    if !(1..=MAX_STEPS).contains(&steps) {
        return None;
    }
    let gain = gain / f64::from(steps);
    let q = if is_apo {
        q
    } else {
        rlc_q(kind, gain, q, steps)
    };
    let width = Width::Q(clamped(q, &QS));
    let filter = Filter {
        kind,
        hertz,
        gain,
        width,
    };
    Some((0..steps).map(move |_| filter))
}

/// The Q in the cookbook of each of `steps` filters of the type RLC, which have
/// this `gain` each, in decibels, and `q` together.
fn rlc_q(kind: Kind, gain: f64, q: f64, steps: u32) -> f64 {
    match kind {
        Kind::Peak => {
            let louder = 10.0f64.powf(gain / 20.0);
            (1.0 + 2.0 * q / f64::from(steps)) / (2.0 * (louder + 1.0 / louder).sqrt())
        }
        Kind::LowShelf | Kind::HighShelf => (1.0 + q) / 2.0,
    }
}

/// The number that `value` is.
fn number(value: &Value) -> Option<f64> {
    let number = match value {
        Value::String(text) => text.trim().parse().ok(),
        _ => value.as_f64(),
    };
    number.filter(|number| number.is_finite())
}

/// Whether `value` is true, if it's one of the two.
fn flag(value: &Value) -> Option<bool> {
    match value {
        Value::String(text) => text.trim().parse().ok(),
        _ => value.as_bool(),
    }
}

#[cfg(test)]
#[path = "tests/easy_effects.rs"]
pub(super) mod tests;
