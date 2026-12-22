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
            r"\{(\\(i|b|u|s|r|p|an|a|c|1c|2c|3c|4c|alpha|1a|2a|3a|4a|k|K|kf|ko|bord|shad|fs|fn|fscx|fscy|fr|frx|fry|frz|fax|fay|blur|be|t|xbord)[-+0-9&HA-Fa-z.]{0,9}|\\(pos|move|t|clip|iclip|fad|fade|org)\([-0-9,.]{0,16}\)?|\\i?clip\(([0-9],)?[-mnlbspc 0-9]{0,24}\)|\\(blur|be)[0-9]{1,4}(\.[0-9])?)*\}"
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

/// A timed line, in a script of any header and any of its styles, how
/// it is at a moment into it, and its style's size; none if it isn't
/// timed.
fn timed_line(tc: &TestCase) -> Option<(Text, Text, f32)> {
    let script = Script::parse(&tc.draw(header()));
    let name = tc.draw(gs::sampled_from(vec!["Default", "Other", "missing"]));
    let line = format!("0,0,{name},,0,0,0,,");
    let line = Dialogue::parse(&line);
    let start = parse(&tc.draw(ass()), Some((&script, &line)))?;
    let timed = start.timed.as_ref()?;
    let text = at(timed, tc.draw(moment())).unwrap();
    Some((start, text, script.style(line.style).size))
}

#[hegel::test]
fn a_line_reads_as_the_same_words_at_any_moment(tc: TestCase) {
    let Some((start, text, _)) = timed_line(&tc) else {
        return;
    };
    assert_well_formed(&text);
    assert_eq!(text.text, start.text);
    assert_eq!(styled_chars(&text), styled_chars(&start));
    assert_eq!(text.placement, start.placement);
}

/// Its outlines are as wide as nothing at least, and its shadows somewhere.
fn assert_drawn_somewhere(text: &Text) {
    for look in text.spans.iter().filter_map(|span| span.look) {
        assert!(look.outline_width.iter().all(|&width| width >= 0.0));
        assert!(look.shadow_offset.iter().all(|offset| offset.is_finite()));
    }
}

#[hegel::test]
fn a_line_at_any_moment_can_be_drawn(tc: TestCase) {
    let Some((_, text, style_size)) = timed_line(&tc) else {
        return;
    };
    assert_drawn_somewhere(&text);
    let styled = text.styled.unwrap();
    // A size of 0 or less is the style's, and a style's is as its script
    // writes it.
    assert!(styled.size.is_finite());
    assert!(
        styled.size > 0.0 || style_size <= 0.0,
        "{} in {style_size}",
        styled.size
    );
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
        assert_drawn_somewhere(&text);
        let styled = text.styled.unwrap();
        assert!((1..=9).contains(&styled.alignment));
        // Sizes and margins as the script writes them.
        assert!(styled.size.is_finite());
        assert!(styled.margins.iter().all(|margin| margin.is_finite()));
    }
}

/// Any of a line's four colors, and its alpha or every color's, set in
/// either order.
#[hegel::test]
fn a_color_and_its_alpha_are_set_in_either_order(tc: TestCase) {
    let (rgb, alpha) = (
        tc.draw(gs::integers::<u32>().max_value(0xff_ffff)),
        tc.draw(gs::integers::<u8>()),
    );
    let slot = tc.draw(gs::integers::<usize>().min_value(1).max_value(4));
    let [red, green, blue, _] = (rgb << 8).to_be_bytes();
    // The fill's is `\c` too.
    let name = if slot == 1 && tc.draw(gs::booleans()) {
        String::new()
    } else {
        slot.to_string()
    };
    let color = format!(r"\{name}c&H{blue:02X}{green:02X}{red:02X}&");
    let alpha_name = if tc.draw(gs::booleans()) {
        "alpha".to_owned()
    } else {
        format!("{slot}a")
    };
    let see_through = format!(r"\{alpha_name}&H{alpha:02X}&");
    let script = Script::parse("");
    let line = Dialogue::parse("0,0,Default,,0,0,0,,");
    let set = |tags: String| {
        let text = parse(&format!("{{{tags}}}x"), Some((&script, &line))).unwrap();
        Slot::ALL[slot - 1].of(&text.spans[0].look.unwrap())
    };
    let expected = (rgb << 8) | u32::from(255 - alpha);
    assert_eq!(set(format!("{color}{see_through}")), expected);
    assert_eq!(set(format!("{see_through}{color}")), expected);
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
        // Placed where it is, or where it moves.
        let place = tc.draw(gs::sampled_from(vec![
            r"{\pos(1,2)}x",
            r"{\move(1,2,3,4)}x",
        ]));
        let (style, source) = (
            if sign { "Sign" } else { "Default" },
            if placed { place } else { "x" },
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
