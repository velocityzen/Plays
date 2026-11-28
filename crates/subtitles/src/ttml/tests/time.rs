use super::*;
use crate::ttml::xml::{Reader, Token};

/// The rates a root element written `<tt {attributes}/>` sets.
fn rates(attributes: &str) -> Rates {
    let document = format!("<tt xmlns:ttp='http://www.w3.org/ns/ttml#parameter' {attributes}/>");
    let mut reader = Reader::new(&document);
    let Some(Token::Start { attributes, .. }) = reader.next() else {
        panic!("a root");
    };
    Rates::of(&attributes)
}

fn close(a: Option<f64>, b: f64) -> bool {
    a.is_some_and(|a| (a - b).abs() < 1e-9)
}

#[test]
fn clock_times_are_hours_minutes_and_seconds_or_frames() {
    let rates = rates("ttp:frameRate='25' ttp:subFrameRate='2'");
    for (expression, seconds) in [
        ("00:00:01", 1.0),
        ("01:02:03", 3723.0),
        ("100:00:00", 360_000.0),
        ("00:00:01.5", 1.5),
        ("00:00:01.25", 1.25),
        (" 00:00:01.250 ", 1.25),
        ("00:00:01:10", 1.4),
        ("00:00:01:10.1", 1.42),
        ("00:00:60", 60.0),
    ] {
        assert!(close(rates.seconds(expression), seconds), "{expression}");
    }
    for nothing in [
        "00:60:00",
        "00:00",
        "00:00:01:02:03",
        "00:00:01.5:02",
        "aa:00:00",
        "00:00:01.",
        "00:00:.5",
        "-1:00:00",
        "00:00:01:",
        "",
    ] {
        assert_eq!(rates.seconds(nothing), None, "{nothing}");
    }
}

#[test]
fn offsets_are_a_number_and_its_metric() {
    let rates = rates("ttp:frameRate='24' ttp:tickRate='10000000'");
    for (expression, seconds) in [
        ("1h", 3600.0),
        ("1.5m", 90.0),
        ("2.5s", 2.5),
        ("1500ms", 1.5),
        ("48f", 2.0),
        ("25000000t", 2.5),
        ("0s", 0.0),
    ] {
        assert!(close(rates.seconds(expression), seconds), "{expression}");
    }
    for nothing in ["1", "s", "1x", ".5s", "5.s", "1 s", "-1s", "1e3s"] {
        assert_eq!(rates.seconds(nothing), None, "{nothing}");
    }
}

#[test]
fn frames_and_ticks_are_counted_as_the_root_says_else_by_default() {
    let defaults = Rates::default();
    assert_eq!(rates(""), defaults);
    assert_eq!(
        (defaults.frames, defaults.sub_frames, defaults.ticks),
        (30.0, 1.0, 1.0)
    );
    // A multiplier, as NTSC's 30000/1001.
    let ntsc = rates("ttp:frameRate='30' ttp:frameRateMultiplier='1000 1001'");
    assert!((ntsc.frames - 30_000.0 / 1001.0).abs() < 1e-9);
    // Ticks a second, where it doesn't say, are its frames' and
    // sub-frames'; else one.
    assert!((ntsc.ticks - ntsc.frames).abs() < 1e-9);
    let sub = rates("ttp:frameRate='25' ttp:subFrameRate='4'");
    assert_eq!((sub.frames, sub.sub_frames, sub.ticks), (25.0, 4.0, 100.0));
    assert_eq!(rates("ttp:tickRate='90000'").ticks, 90_000.0);
    assert_eq!(rates("ttp:tickRate=' 90000 '").ticks, 90_000.0);
    assert_eq!(rates("ttp:subFrameRate='4'").ticks, 1.0);
    // What it can't count by is passed over.
    for wrong in [
        "ttp:frameRate='0'",
        "ttp:frameRate='-25'",
        "ttp:frameRate='x'",
        "ttp:frameRate='inf'",
        "ttp:tickRate='0'",
        "ttp:frameRateMultiplier='1000'",
        "ttp:frameRateMultiplier='1 0'",
        "ttp:frameRateMultiplier='a b'",
        "ttp:frameRateMultiplier='-1 1'",
    ] {
        assert_eq!(rates(wrong), defaults, "{wrong}");
    }
    // Times past what's finite are none.
    assert_eq!(
        rates("ttp:tickRate='1'").seconds(&format!("{}t", "9".repeat(400))),
        None
    );
}
