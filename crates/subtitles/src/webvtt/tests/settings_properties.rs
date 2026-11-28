use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// A cue's settings, of every kind, read or not, in any order.
#[hegel::composite]
fn settings(tc: &TestCase) -> String {
    let setting = gs::from_regex(
        r"line:(auto|-?[0-9]{1,3}(\.[0-9])?|[0-9]{1,3}(\.[0-9]{1,2})?%)(,(start|center|end|x))?|position:(auto|[0-9]{1,3}(\.[0-9]{1,2})?%)(,(line-left|center|line-right|auto))?|size:[0-9]{1,3}(\.[0-9])?%|align:(start|center|end|left|right|middle)|region:(r|s)|vertical:(rl|lr)|[a-z]{1,5}:[a-z0-9%]{0,4}",
    )
    .fullmatch(true);
    tc.draw(gs::vecs(setting).max_size(6)).join(" ")
}

/// A file's regions: `r` in it, `s` not.
fn regions() -> Regions {
    let mut regions = Regions::default();
    regions.add("id:r width:40% regionanchor:10%,100% viewportanchor:20%,90%");
    regions
}

#[hegel::test]
fn a_box_is_on_the_picture(tc: TestCase) {
    let settings = tc.draw(settings());
    let Some(cue_box) = CueBox::of_in(&settings, &regions()) else {
        return;
    };
    if let Some((left, width)) = cue_box.across {
        assert!(left >= 0.0 && width >= 0.0, "{settings}: {left}, {width}");
        assert!(left + width <= 1.0 + 1e-6, "{settings}: {left}, {width}");
    }
    if cue_box.region.is_some() {
        assert_eq!(cue_box.line, None);
    }
    if let Some(Line::Share { at, .. }) = cue_box.line {
        assert!((0.0..=1.0).contains(&at));
    }
}

#[hegel::test]
fn a_box_written_reads_back_as_itself(tc: TestCase) {
    let settings = tc.draw(settings());
    let Some(cue_box) = CueBox::of(&settings) else {
        return;
    };
    let written = cue_box.to_string();
    let Some(read) = CueBox::of(&written) else {
        // Where nothing places it but the defaults.
        assert!(written.is_empty() && cue_box.line.is_none() && cue_box.across.is_none());
        return;
    };
    let near = |a: f32, b: f32| (a - b).abs() <= 1e-4;
    assert_eq!(read.align, cue_box.align, "{settings} as {written}");
    match (read.line, cue_box.line) {
        (
            Some(Line::Share { at, anchor }),
            Some(Line::Share {
                at: was,
                anchor: had,
            }),
        ) => {
            assert!(near(at, was) && anchor == had, "{settings} as {written}");
        }
        (line, was) => assert_eq!(line, was, "{settings} as {written}"),
    }
    match (read.across, cue_box.across) {
        (Some((left, width)), Some((was, wide))) => {
            assert!(
                near(left, was) && near(width, wide),
                "{settings} as {written}"
            );
        }
        (across, was) => assert_eq!(across, was, "{settings} as {written}"),
    }
}

#[hegel::test]
fn any_settings_are_a_box_or_none(tc: TestCase) {
    let settings = tc.draw(gs::text().max_size(60));
    if let Some(cue_box) = CueBox::of_in(&settings, &regions()) {
        let _ = cue_box.to_string();
    }
}
