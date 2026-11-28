use hegel::TestCase;
use hegel::generators as gs;

use super::*;

fn near(seen: Option<f64>, expected: f64) -> bool {
    seen.is_some_and(|seen| (seen - expected).abs() <= 1e-9 * expected.max(1.0))
}

#[hegel::test]
fn clock_times_read_back_as_written(tc: TestCase) {
    let rates = Rates::default();
    let hours = tc.draw(gs::integers::<u32>().max_value(999));
    let minutes = tc.draw(gs::integers::<u32>().max_value(59));
    let seconds = tc.draw(gs::integers::<u32>().max_value(59));
    let fraction = tc.draw(gs::from_regex(r"[0-9]{1,4}").fullmatch(true));
    let whole = f64::from(hours * 3600 + minutes * 60 + seconds);
    let written = format!("{hours:02}:{minutes:02}:{seconds:02}");
    assert!(near(rates.seconds(&written), whole), "{written}");
    let part = fraction.parse::<f64>().unwrap() / 10_f64.powi(fraction.len() as i32);
    let fractional = format!(" {written}.{fraction}\t");
    assert!(
        near(rates.seconds(&fractional), whole + part),
        "{fractional}"
    );
    let frames = tc.draw(gs::integers::<u32>().max_value(29));
    let framed = format!("{written}:{frames:02}");
    assert!(
        near(rates.seconds(&framed), whole + f64::from(frames) / 30.0),
        "{framed}"
    );
}

#[hegel::test]
fn offsets_are_their_number_in_their_metric(tc: TestCase) {
    let rates = Rates {
        frames: tc.draw(gs::floats::<f64>().min_value(1.0).max_value(120.0)),
        sub_frames: 1.0,
        ticks: tc.draw(gs::floats::<f64>().min_value(1.0).max_value(1e7)),
    };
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
        let written = format!("{number}{metric}");
        assert!(near(rates.seconds(&written), seconds), "{written}");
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
