use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Rates of any frames, sub-frames and ticks a second.
#[hegel::composite]
fn rates(tc: &TestCase) -> Rates {
    Rates {
        frames: tc.draw(gs::floats::<f64>().min_value(1.0).max_value(120.0)),
        sub_frames: tc.draw(gs::floats::<f64>().min_value(1.0).max_value(100.0)),
        ticks: tc.draw(gs::floats::<f64>().min_value(1.0).max_value(1e7)),
    }
}

/// A clock time is its hours, minutes and seconds, and a fraction of a
/// second or frames and sub-frames, counted as its rates say, but for
/// minutes past 59, a fraction with frames, or more parts; worked out as
/// the same sums, so to the bit.
#[hegel::test]
fn clock_times_read_back_as_written(tc: TestCase) {
    let rates = tc.draw(rates());
    let hours = tc.draw(gs::integers::<u32>().max_value(999));
    let minutes = tc.draw(gs::integers::<u32>().max_value(99));
    let seconds = tc.draw(gs::integers::<u32>().max_value(59));
    let fraction = tc.draw(gs::from_regex(r"[0-9]{1,4}").fullmatch(true));
    let frames = tc.draw(gs::integers::<u32>().max_value(29));
    let sub_frames = tc.draw(gs::from_regex(r"[0-9]{1,2}").fullmatch(true));
    let whole = f64::from(hours) * 3600.0 + f64::from(minutes) * 60.0 + f64::from(seconds);
    let written = format!("{hours:02}:{minutes:02}:{seconds:02}");
    let part = fraction.parse::<f64>().unwrap() / 10_f64.powi(fraction.len() as i32);
    let sub_frame = sub_frames.parse::<f64>().unwrap() / rates.sub_frames;
    let clock = minutes < 60;
    for (written, seconds) in [
        (written.clone(), Some(whole)),
        (format!(" {written}.{fraction}\t"), Some(whole + part)),
        (
            format!("{written}:{frames:02}"),
            Some(whole + f64::from(frames) / rates.frames),
        ),
        (
            format!("{written}:{frames:02}.{sub_frames}"),
            Some(whole + (f64::from(frames) + sub_frame) / rates.frames),
        ),
        (format!("{written}.{fraction}:{frames:02}"), None),
        (format!("{written}:{frames:02}:{frames:02}"), None),
    ] {
        let seconds = seconds.filter(|_| clock);
        assert_eq!(rates.seconds(&written), seconds, "{written}");
    }
}

#[hegel::test]
fn offsets_are_their_number_in_their_metric(tc: TestCase) {
    let rates = tc.draw(rates());
    let whole = tc.draw(gs::integers::<u32>());
    let fraction = tc.draw(gs::optional(gs::from_regex(r"[0-9]{1,3}").fullmatch(true)));
    let number = match &fraction {
        Some(fraction) => format!("{whole}.{fraction}"),
        None => whole.to_string(),
    };
    let value: f64 = number.parse().unwrap();
    for (metric, seconds) in [
        ("h", value * 3600.0),
        ("m", value * 60.0),
        ("s", value),
        ("ms", value / 1000.0),
        ("f", value / rates.frames),
        ("t", value / rates.ticks),
    ] {
        // Worked out as the same product, so to the bit.
        let written = format!("{number}{metric}");
        assert_eq!(rates.seconds(&written), Some(seconds), "{written}");
    }
    assert_eq!(rates.seconds(&format!("{number}x")), None);
    assert_eq!(rates.seconds(&format!("-{number}s")), None);
}

#[hegel::test]
fn any_expression_is_a_finite_time_none_before_zero_or_none(tc: TestCase) {
    let expression = tc.draw(gs::text().max_size(24));
    let rates = Rates {
        frames: tc.draw(gs::floats::<f64>().min_value(0.001).max_value(1e6)),
        sub_frames: tc.draw(gs::floats::<f64>().min_value(0.001).max_value(1e6)),
        ticks: tc.draw(gs::floats::<f64>().min_value(0.001).max_value(1e9)),
    };
    if let Some(seconds) = rates.seconds(&expression) {
        assert!(
            seconds.is_finite() && seconds >= 0.0,
            "{expression}: {seconds}"
        );
    }
}
