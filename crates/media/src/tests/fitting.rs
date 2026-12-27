use super::*;

/// The lines of a script, `count` of them, each 1 to 4 seconds long and 0.5
/// to 6.5 after the last, laid out as `seed` has it.
fn script(count: usize, seed: u64) -> Vec<(f64, f64)> {
    let mut state = seed;
    let mut next = move || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as f64 / (1u64 << 31) as f64
    };
    let mut at = 5.0;
    (0..count)
        .map(|_| {
            let line = (at, at + 1.0 + 3.0 * next());
            at = line.1 + 0.5 + 6.0 * next();
            line
        })
        .collect()
}

/// Speech where `fit` places `lines`, for as long as they last and a
/// minute after: each frame within one speech, the rest none.
fn spoken(lines: &[(f64, f64)], fit: Fit) -> Speech {
    let end = lines
        .iter()
        .map(|&(_, end)| fit.place(end))
        .fold(0.0, f64::max);
    let mut scores = vec![0.0; ((end + 60.0) / FRAME) as usize];
    for &(start, end) in lines {
        let frames = scores.len();
        let frame = |time: f64| ((time / FRAME).max(0.0) as usize).min(frames);
        let (from, to) = (frame(fit.place(start)), frame(fit.place(end)));
        scores[from..to].fill(1.0);
    }
    Speech { scores }
}

/// The speed from the frame rate named `from` to the one named `to`.
fn from_to(from: &str, to: &str) -> Speed {
    speeds()
        .into_iter()
        .find(
            |speed| matches!(speed, Speed::Rates { from: f, to: t, .. } if *f == from && *t == to),
        )
        .expect("a speed tried")
}

/// Whether `found` is `fit`, to a frame.
fn found(found: Result<Fit, Unfit>, fit: Fit) {
    let found = found.expect("fitted");
    assert_eq!(found.speed, fit.speed);
    assert!(
        (found.offset - fit.offset).abs() <= FRAME,
        "{found:?} for {fit:?}"
    );
}

#[test]
fn finds_subtitles_timed_for_another_frame_rate_and_off() {
    let lines = script(300, 7);
    for fit in [
        Fit {
            speed: from_to("23.976", "25"),
            offset: 3.2,
        },
        Fit {
            speed: from_to("25", "23.976"),
            offset: -41.0,
        },
        Fit {
            speed: from_to("24", "25"),
            offset: 0.0,
        },
        Fit {
            speed: from_to("29.97", "25"),
            offset: 12.5,
        },
    ] {
        found(super::fit(&lines, &spoken(&lines, fit)), fit);
    }
}

#[test]
fn keeps_them_as_timed_where_they_are_but_for_an_offset() {
    let lines = script(300, 7);
    for offset in [0.0, -12.5, 59.0] {
        let fit = Fit {
            speed: Speed::AsTimed,
            offset,
        };
        found(super::fit(&lines, &spoken(&lines, fit)), fit);
    }
}

#[test]
fn hears_past_speech_they_leave_out_and_lines_with_none() {
    let lines = script(300, 7);
    let fit = Fit {
        speed: from_to("23.976", "25"),
        offset: -7.0,
    };
    let mut speech = spoken(&lines, fit);
    // A third of what's said with no line, as songs and crowds are, and a
    // third of the lines over none, as some heard too softly are.
    for (frame, score) in speech.scores.iter_mut().enumerate() {
        if frame % 3000 < 1000 {
            *score = 1.0 - *score;
        }
    }
    found(super::fit(&lines, &speech), fit);
}

#[test]
fn turns_down_another_videos_subtitles() {
    let theirs = Fit {
        speed: Speed::AsTimed,
        offset: 0.0,
    };
    let speech = spoken(&script(300, 7), theirs);
    assert_eq!(super::fit(&script(300, 99), &speech), Err(Unfit::NoMatch));
}

#[test]
fn turns_down_too_few_lines_to_tell() {
    let fit = Fit {
        speed: Speed::AsTimed,
        offset: 0.0,
    };
    let lines = script(MIN_LINES - 1, 7);
    assert_eq!(
        super::fit(&lines, &spoken(&script(300, 7), fit)),
        Err(Unfit::FewLines)
    );
    // Flashes and titles held aren't lines to fit.
    let flashes: Vec<(f64, f64)> = script(100, 7)
        .into_iter()
        .map(|(start, _)| (start, start + 0.1))
        .chain((0..100).map(|i| (f64::from(i) * 20.0, f64::from(i) * 20.0 + 15.0)))
        .collect();
    assert_eq!(
        super::fit(&flashes, &spoken(&script(300, 7), fit)),
        Err(Unfit::FewLines)
    );
}

#[test]
fn turns_down_sound_with_too_little_speech() {
    let lines = script(300, 7);
    assert_eq!(super::fit(&lines, &Speech::default()), Err(Unfit::NoSpeech));
    let silence = Speech {
        scores: vec![0.0; 100_000],
    };
    assert_eq!(super::fit(&lines, &silence), Err(Unfit::NoSpeech));
    let mut mumbled = silence;
    mumbled.scores[..500].fill(0.4);
    mumbled.scores[500..900].fill(1.0);
    assert_eq!(super::fit(&lines, &mumbled), Err(Unfit::NoSpeech));
}

/// Scores that are no numbers, as of broken sound, are no speech, and the
/// speech around them is still fitted to.
#[test]
fn takes_scores_that_are_no_numbers_for_silence() {
    let lines = script(100, 9);
    let fit = Fit {
        speed: Speed::AsTimed,
        offset: 3.0,
    };
    for broken in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut speech = spoken(&lines, fit);
        let silence = (speech.scores.iter())
            .position(|&score| score == 0.0)
            .unwrap();
        speech.scores[silence] = broken;
        found(super::fit(&lines, &speech), fit);

        speech.scores.fill(broken);
        assert_eq!(super::fit(&lines, &speech), Err(Unfit::NoSpeech));
    }
}

#[test]
fn tries_each_frame_rate_to_each_other_once() {
    let speeds = speeds();
    assert_eq!(speeds[0], Speed::AsTimed);
    for (from, to) in [
        ("23.976", "25"),
        ("25", "23.976"),
        ("24", "25"),
        ("23.976", "29.97"),
    ] {
        let speed = from_to(from, to);
        let ratio = from.parse::<f64>().unwrap() / to.parse::<f64>().unwrap();
        assert!((speed.ratio() - ratio).abs() < 1e-3, "{speed:?}");
    }
    for (i, speed) in speeds.iter().enumerate() {
        assert!((1.0 / MAX_CHANGE..=MAX_CHANGE).contains(&speed.ratio()));
        for other in &speeds[i + 1..] {
            assert!(
                (speed.ratio() - other.ratio()).abs() > 1e-9,
                "{speed:?} {other:?}"
            );
        }
    }
    // 24 to 23.976 is 30 to 29.97, tried once.
    assert!(!speeds.iter().any(|speed| matches!(
        speed,
        Speed::Rates {
            from: "30",
            to: "29.97",
            ..
        }
    )));
}

/// People talk nearly all through, over the gaps between lines and on
/// long after the last, but for a pause either side of each line's
/// speech: the lines fit where they cover speech, not where a speed
/// stretching them covers more of it.
#[test]
fn fits_them_to_speech_that_barely_stops() {
    let lines = script(300, 7);
    let fit = Fit {
        speed: Speed::AsTimed,
        offset: 2.0,
    };
    let mut speech = spoken(&lines, fit);
    let frames = speech.scores.len() * 3 / 2;
    speech.scores = vec![1.0; frames];
    let frame = |time: f64| ((time / FRAME).max(0.0) as usize).min(frames);
    for &(start, end) in &lines {
        let (start, end) = (fit.place(start), fit.place(end));
        speech.scores[frame(start - 0.3)..frame(start)].fill(0.0);
        speech.scores[frame(end)..frame(end + 0.3)].fill(0.0);
    }
    found(super::fit(&lines, &speech), fit);
}

/// Speech a twentieth of a percent slower than the lines are timed,
/// halfway to 24 frames a second from 23.976, fits them as well either
/// way, a speed barely better: they're kept as they're timed.
#[test]
fn keeps_them_as_timed_where_another_speed_fits_them_barely_better() {
    let lines = script(300, 7);
    let between = Fit {
        speed: Speed::Rates {
            from: "",
            to: "",
            ratio: 1.0005,
        },
        offset: 1.0,
    };
    let fitted = super::fit(&lines, &spoken(&lines, between)).expect("fitted");
    assert_eq!(fitted.speed, Speed::AsTimed);
}

/// Two fifths of what's said with no line and lines with no speech: the
/// best offset stands out only from those not next to it, which score
/// nearly as well, and is found all the same.
#[test]
fn finds_them_standing_out_only_from_offsets_not_next_to_theirs() {
    let lines = script(300, 7);
    let fit = Fit {
        speed: Speed::AsTimed,
        offset: 1.0,
    };
    let mut speech = spoken(&lines, fit);
    for (frame, score) in speech.scores.iter_mut().enumerate() {
        if frame % 3000 < 1200 {
            *score = 1.0 - *score;
        }
    }
    found(super::fit(&lines, &speech), fit);
}
