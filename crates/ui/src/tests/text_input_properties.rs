use hegel::TestCase;
use hegel::generators as gs;

use super::*;

#[hegel::test]
fn any_utf16_offset_lands_on_a_character_and_each_goes_there_and_back(tc: TestCase) {
    let text = tc.draw(gs::text());
    let offset = tc.draw(gs::integers::<usize>().max_value(63));
    let byte = utf8_offset(&text, offset);
    assert!(text.is_char_boundary(byte));
    assert!(utf16_offset(&text, byte) >= offset.min(text.encode_utf16().count()));
    for (start, _) in text.char_indices() {
        assert_eq!(utf8_offset(&text, utf16_offset(&text, start)), start);
    }
}

#[hegel::test]
fn any_range_slices_the_text(tc: TestCase) {
    let text = tc.draw(gs::text());
    let start = tc.draw(gs::integers::<usize>().max_value(63));
    let end = tc.draw(gs::integers::<usize>().max_value(63));
    let range = within(&text, start..end);
    assert!(range.start <= range.end);
    let _ = &text[range];
    let _ = &text[utf8_range(&text, &(start..end))];
}

#[hegel::test]
fn the_lines_of_any_text_make_it_again_and_each_offset_is_on_the_one_that_holds_it(tc: TestCase) {
    let text = tc.draw(gs::text().alphabet("aé中😀 \n\r").max_size(24));
    let starts = line_starts(&text);
    let lines: Vec<&str> = (0..starts.len())
        .map(|line| &text[line_range(&text, &starts, line)])
        .collect();
    assert_eq!(lines.join("\n"), text);
    assert!(lines.iter().all(|line| !line.contains('\n')));
    for offset in 0..=text.len() {
        let range = line_range(&text, &starts, line_of(&starts, offset));
        assert!(
            range.contains(&offset) || range.end == offset,
            "{offset} in {range:?}"
        );
    }
}

#[hegel::test]
fn any_text_made_one_line_has_no_line_break_and_the_same_words(tc: TestCase) {
    let text = tc.draw(gs::text().alphabet("ab \t\n\r").max_size(24));
    let line = one_line(&text);
    assert!(!line.contains(['\n', '\r']), "{line:?}");
    assert_eq!(line, line.trim(), "{line:?}");
    assert!(
        line.split_whitespace().eq(text.split_whitespace()),
        "{text:?} made {line:?}"
    );
}
