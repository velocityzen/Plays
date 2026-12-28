//! The text format of Equalizer APO.
//!
//! Each line is a command and what it sets, for example
//! `Filter 1: ON PK Fc 1000 Hz Gain 3 dB Q 1.41` or
//! `GraphicEQ: 100 3; 1000 0; 10000 -2`. All other lines are ignored, as
//! Equalizer APO does.

use std::str::SplitWhitespace;

use super::{
    Change, FREQUENCIES, Filter, Kind, MAX_GAIN, PresetFileError, QS, Width, clamped, unknown,
};

/// How steep a shelf is if its line does not say it. 1 is 12 dB per octave.
const SHELF_SLOPE: f64 = 0.9;

/// What the lines of `text` do to the sound.
pub(super) fn read(text: &str) -> Result<Vec<Change>, PresetFileError> {
    let mut changes = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let Some((command, rest)) = line.split_once(':') else {
            continue;
        };
        let command = command.split_whitespace().next().unwrap_or_default();
        let incomplete = PresetFileError::Line(index + 1);
        match command.to_ascii_lowercase().as_str() {
            "filter" => changes.extend(read_filter(rest, incomplete)?.map(Change::Filter)),
            "graphiceq" => changes.push(read_curve(rest).ok_or(incomplete)?),
            "channel" if !rest.trim().eq_ignore_ascii_case("all") => {
                return Err(PresetFileError::Channels);
            }
            _ => {}
        }
    }
    Ok(changes)
}

/// The filter that `text` sets, or `None` for one that's off. It's `incomplete`
/// without a number that the filter needs.
fn read_filter(text: &str, incomplete: PresetFileError) -> Result<Option<Filter>, PresetFileError> {
    let mut words = text.split_whitespace();
    let state = words.next().unwrap_or_default();
    let name = words.next().unwrap_or("None");
    if state.eq_ignore_ascii_case("off") || name.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    if !state.eq_ignore_ascii_case("on") {
        return Err(incomplete);
    }
    let kind = match name.to_ascii_uppercase().as_str() {
        "PK" | "PEQ" | "MODAL" => Kind::Peak,
        "LS" | "LSC" => Kind::LowShelf,
        "HS" | "HSC" => Kind::HighShelf,
        _ => return Err(unknown(name)),
    };
    let (mut hertz, mut gain, mut width) = (None, None, None);
    // The slope of a shelf comes first, without a name: `LSC 10.8 dB Fc …`.
    if kind != Kind::Peak {
        width = Some(Width::Slope(SHELF_SLOPE));
        if let Some(slope) = number(&mut words.clone()) {
            words.next();
            if !name.ends_with(['C', 'c']) {
                // Such a shelf counts from its corner, not from its middle.
                return Err(PresetFileError::Filter(format!("{name} {slope} dB")));
            }
            width = Some(Width::Slope((slope / 12.0).clamp(*QS.start(), 1.0)));
        }
    }
    while let Some(word) = words.next() {
        match word.to_ascii_lowercase().as_str() {
            "fc" => hertz = Some(number(&mut words)),
            "gain" => gain = Some(number(&mut words)),
            "q" => width = number(&mut words).map(|q| Width::Q(clamped(q, &QS))),
            "oct" => {
                width = number(&mut words).map(|octaves| Width::Octaves(clamped(octaves, &QS)));
            }
            _ => {}
        }
    }
    let filter = || {
        Some(Filter {
            kind,
            hertz: clamped(hertz??, &FREQUENCIES),
            gain: gain??.clamp(-MAX_GAIN, MAX_GAIN),
            width: width?,
        })
    };
    filter().map(Some).ok_or(incomplete)
}

/// The curve through the points that `text` sets, such as `100 3; 1000 0`.
fn read_curve(text: &str) -> Option<Change> {
    let mut points = Vec::new();
    for point in text.split(';').filter(|point| !point.trim().is_empty()) {
        let mut words = point.split_whitespace();
        let (hertz, gain) = (number(&mut words)?, number(&mut words)?);
        points.push((
            clamped(hertz, &FREQUENCIES),
            gain.clamp(-MAX_GAIN, MAX_GAIN),
        ));
    }
    points.sort_by(|(one, _), (other, _)| one.total_cmp(other));
    (!points.is_empty()).then_some(Change::Curve(points))
}

/// The number that comes next in `words`, also with its unit right after it, as
/// in `100Hz`.
fn number(words: &mut SplitWhitespace) -> Option<f64> {
    let word = words.next()?;
    let number = word.trim_end_matches(|letter: char| letter.is_ascii_alphabetic());
    number
        .parse()
        .ok()
        .filter(|number: &f64| number.is_finite())
}

#[cfg(test)]
#[path = "tests/equalizer_apo.rs"]
mod tests;
