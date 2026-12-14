use hegel::TestCase;
use hegel::generators::{self as gs, Generator};

use super::*;
use crate::cue::properties::assert_well_formed;
use crate::text::parse_plain;

/// ASS dialogue text: override blocks of the tags read, turns, slants,
/// stretches and blurs among them, and some that aren't, transitions of
/// them, line breaks and hard spaces among any text, and braces left
/// open.
#[hegel::composite]
fn ass(tc: &TestCase) -> String {
    let piece = hegel::one_of!(
        gs::text(),
        gs::from_regex(
            r"\{(\\(i|b|u|s|r|p|an|a|c|1c|2c|3c|4c|alpha|1a|2a|3a|4a|k|K|kf|ko|bord|shad|fs|fn|fscx|fscy|fr|frx|fry|frz|fax|fay|blur|be|t|xbord)[-+0-9&HA-Fa-z.]{0,9}|\\(pos|move|t|clip|iclip|fad|fade|org)\([-0-9,.]{0,16}\)?|\\i?clip\(([0-9],)?[-mnlbspc 0-9]{0,24}\))*\}"
        ),
        gs::from_regex(concat!(
            r"\{(\\move\(([-0-9]{1,4},){3,5}[-0-9]{1,4}\)|\\fade?\(([-0-9]{1,4},){1,6}[-0-9]{1,4}\)",
            r"|\\i?clip\(([-0-9]{1,4},){3}[-0-9]{1,4}\)|\\t\(([-0-9.]{1,4},){0,3}",
            r"(\\(c|3c|alpha|1a|fs|bord|shad|b|frz|fry|fax|fscx|blur|be)[-+0-9&HA-Fa-f.]{0,9}|\\i?clip\(([-0-9]{1,4},){3}[-0-9]{1,4}\))*\))*\}"
        )),
        gs::sampled_from(vec![r"\N", r"\n", r"\h", "{", "}", " "]).map(str::to_owned),
    );
    tc.draw(gs::vecs(piece).max_size(11)).concat()
}

/// A script's header: sections, sizes and styles, with any values.
#[hegel::composite]
fn header(tc: &TestCase) -> String {
    let line = hegel::one_of!(
        gs::sampled_from(vec![
            "[Script Info]",
            "[V4+ Styles]",
            "[V4 Styles]",
            "[Events]"
        ])
        .map(str::to_owned),
        gs::from_regex(r"PlayRes[XY]: ?-?[0-9]{0,12}(\.[0-9]{0,3})?"),
        gs::from_regex(
            r"Format: ?(Name|Fontname|Fontsize|Bold|Alignment|Outline|Shadow|MarginL|MarginV|BorderStyle|PrimaryColour)(, ?(Name|Fontsize|Bold|Alignment|Outline|Shadow|MarginR|MarginV|BorderStyle|BackColour)){0,6}"
        ),
        gs::from_regex(r"Style: ?(Default|Other|[a-z]{0,3})(,[-&Ha-fA-F0-9.]{0,12}){0,23}"),
        gs::text(),
    );
    tc.draw(gs::vecs(line).max_size(9)).join("\n")
}

/// Each character of `text` and whether it's italic and bold.
fn styled_chars(text: &Text) -> Vec<(char, bool, bool)> {
    let mut chars = Vec::new();
    let mut at = 0;
    for span in &text.spans {
        let part = &text.text[at..at + span.len];
        chars.extend(part.chars().map(|c| (c, span.italic, span.bold)));
        at += span.len;
    }
    chars
}

#[hegel::test]
fn a_line_of_a_plain_script_reads_as_it_does_without_one(tc: TestCase) {
    let source = tc.draw(ass());
    let script = Script::parse("");
    let line = Dialogue::parse("0,0,Default,,0,0,0,,");
    let styled = parse(&source, Some((&script, &line)));
    let unstyled = parse(&source, None);
    if let Some(styled) = &styled {
        assert_well_formed(styled);
        assert!(styled.spans.iter().all(|span| span.look.is_some()));
        let drawings = &styled.styled.as_ref().unwrap().drawings;
        assert!(
            drawings
                .iter()
                .all(|drawn| styled.text[drawn.at..].starts_with('\u{a0}'))
        );
    }
    // Its drawings left out, as they're skipped without one.
    let bare = styled.and_then(Text::without_drawings);
    assert_eq!(bare.is_some(), unstyled.is_some());
    let (Some(bare), Some(unstyled)) = (bare, unstyled) else {
        return;
    };
    assert_well_formed(&bare);
    assert_eq!(styled_chars(&bare), styled_chars(&unstyled));
    assert_eq!(bare.placement, unstyled.placement);
    assert!(bare.styled.is_some() && unstyled.styled.is_none());
}

/// Karaoke syllables, each as long as an `i32` of milliseconds holds,
/// which together can be longer.
#[hegel::composite]
fn syllables(tc: &TestCase) -> String {
    let syllable = hegel::tuples!(
        gs::sampled_from(vec!["k", "K", "kf", "ko"]),
        gs::integers::<i32>().min_value(0).max_value(i32::MAX / 10),
        gs::from_regex("[a-z ]{1,3}").fullmatch(true),
    );
    let syllables = tc.draw(gs::vecs(syllable).max_size(6));
    syllables
        .into_iter()
        .map(|(tag, length, text)| format!("{{\\{tag}{length}}}{text}"))
        .collect()
}

#[hegel::test]
fn karaoke_syllables_never_go_back(tc: TestCase) {
    let source = tc.draw(hegel::one_of!(ass(), syllables()));
    // But for `\kt`, which sets when the next starts, lengths less than
    // none, and lengths that add up past an `i32`, where times wrap as
    // libass's do.
    let lengths: Vec<f64> = source
        .split('\\')
        .skip(1)
        .filter_map(|tag| {
            let length = ["kf", "ko", "k", "K"]
                .iter()
                .find_map(|name| tag.strip_prefix(name))?;
            Some(double(length.trim_start_matches('(')) * 10.0)
        })
        .collect();
    let backwards = lengths.iter().any(|&length| length < 0.0)
        || lengths.iter().sum::<f64>() >= f64::from(i32::MAX);
    if source.contains(r"\kt") || backwards {
        return;
    }
    let script = Script::parse("");
    let line = Dialogue::parse("0,0,Default,,0,0,0,,");
    let Some(text) = parse(&source, Some((&script, &line))) else {
        return;
    };
    let sung: Vec<i32> = text
        .spans
        .iter()
        .filter_map(|span| span.look?.syllable())
        .map(|karaoke| karaoke.at)
        .collect();
    assert!(sung.is_sorted(), "{sung:?}");
}

/// A moment into a line, and how long it shows.
#[hegel::composite]
fn moment(tc: &TestCase) -> Moment {
    let milliseconds = || gs::integers::<i64>().min_value(0).max_value(100_000);
    Moment {
        since: tc.draw(milliseconds()),
        duration: tc.draw(milliseconds()),
    }
}

#[hegel::test]
fn a_line_reads_as_the_same_words_at_any_moment_and_can_be_drawn(tc: TestCase) {
    let source = tc.draw(ass());
    let script = Script::parse("");
    let line = Dialogue::parse("0,0,Default,,0,0,0,,");
    let Some(start) = parse(&source, Some((&script, &line))) else {
        return;
    };
    let Some(timed) = &start.timed else {
        return;
    };
    let text = at(timed, tc.draw(moment())).unwrap();
    assert_well_formed(&text);
    assert_eq!(text.text, start.text);
    assert_eq!(styled_chars(&text), styled_chars(&start));
    assert_eq!(text.placement, start.placement);
    let styled = text.styled.unwrap();
    assert!(styled.size > 0.0 && styled.size.is_finite());
    assert!(styled.outline.iter().all(|&width| width >= 0.0));
    assert!(styled.shadow.iter().all(|offset| offset.is_finite()));
    assert!(
        styled
            .position
            .is_none_or(|(x, y)| x.is_finite() && y.is_finite())
    );
    assert!(
        styled
            .origin
            .is_none_or(|(x, y)| x.is_finite() && y.is_finite())
    );
    for turn in text
        .spans
        .iter()
        .filter_map(|span| span.look)
        .map(|look| look.turn)
    {
        let numbers = turn.angles.iter().chain(&turn.slant);
        assert!(numbers.into_iter().all(|v| v.is_finite()), "{turn:?}");
        assert!((1e-3..=1e3).contains(&turn.stretch), "{turn:?}");
    }
    for look in text.spans.iter().filter_map(|span| span.look) {
        assert!((0.0..=100.0).contains(&look.blur), "{look:?}");
        assert!(look.be <= 127, "{look:?}");
    }
    if let Some(clip) = styled.clip {
        let [left, top, right, bottom] = clip.rect;
        assert!(left <= right && top <= bottom, "{clip:?}");
    }
}

#[hegel::test]
fn any_header_gives_a_canvas_and_styles_lines_can_be_drawn_in(tc: TestCase) {
    let script = Script::parse(&tc.draw(header()));
    let (width, height) = script.canvas;
    assert!(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0);
    let name = tc.draw(gs::sampled_from(vec!["Default", "Other", "missing"]));
    let source = format!("0,0,{name},,0,0,0,,");
    let line = Dialogue::parse(&source);
    let text = tc.draw(ass());
    if let Some(text) = parse(&format!("x{text}"), Some((&script, &line))) {
        let styled = text.styled.unwrap();
        assert!((1..=9).contains(&styled.alignment));
        // Sizes and margins as the script writes them.
        assert!(styled.size.is_finite());
        assert!(styled.outline.iter().all(|&width| width >= 0.0));
        assert!(styled.shadow.iter().all(|offset| offset.is_finite()));
        assert!(styled.margins.iter().all(|margin| margin.is_finite()));
    }
}

#[hegel::test]
fn a_color_and_its_alpha_are_set_in_either_order(tc: TestCase) {
    let (rgb, alpha) = (
        tc.draw(gs::integers::<u32>().max_value(0xff_ffff)),
        tc.draw(gs::integers::<u8>()),
    );
    let [red, green, blue, _] = (rgb << 8).to_be_bytes();
    let color = format!(r"\c&H{blue:02X}{green:02X}{red:02X}&");
    let see_through = format!(r"\1a&H{alpha:02X}&");
    let script = Script::parse("");
    let line = Dialogue::parse("0,0,Default,,0,0,0,,");
    let fill = |tags: String| {
        let text = parse(&format!("{{{tags}}}x"), Some((&script, &line))).unwrap();
        text.spans[0].look.unwrap().fill
    };
    let expected = (rgb << 8) | u32::from(255 - alpha);
    assert_eq!(fill(format!("{color}{see_through}")), expected);
    assert_eq!(fill(format!("{see_through}{color}")), expected);
}

#[hegel::test]
fn any_ass_text_reads_as_lines_its_spans_cover(tc: TestCase) {
    if let Some(text) = parse_ass(&tc.draw(ass())) {
        assert_well_formed(&text);
    }
}

#[hegel::test]
fn ass_text_with_nothing_to_read_in_it_reads_as_plain(tc: TestCase) {
    // A tab is a space in ASS, and lines keep other blanks.
    let source = tc.draw(gs::from_regex(r"(?:[^{\\\s]| )*"));
    assert_eq!(parse_ass(&source), parse_plain(&source));
}

#[hegel::test]
fn a_line_is_script_sized_if_placed_or_more_of_its_styles_lines_are_than_not(tc: TestCase) {
    let mut script = crate::ass::testing::script();
    // Each style's lines so far: placed, and not.
    let mut counts = [[0_u32; 2]; 2];
    let lines = tc.draw(gs::vecs(hegel::tuples!(gs::booleans(), gs::booleans())).max_size(24));
    for (sign, placed) in lines {
        let (style, source) = (
            if sign { "Sign" } else { "Default" },
            if placed { r"{\pos(1,2)}x" } else { "x" },
        );
        let event = format!("0,0,{style},,0,0,0,,{source}");
        let text = parse_event(&event, Some(&mut script), &Defaults::default()).unwrap();
        let [placed_so_far, not_so_far] = &mut counts[usize::from(sign)];
        let not = *not_so_far + u32::from(!placed);
        assert_eq!(
            text.styled.unwrap().script_sized,
            placed || *placed_so_far > not
        );
        *placed_so_far += u32::from(placed);
        *not_so_far = not;
    }
}
