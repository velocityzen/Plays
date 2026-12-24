use hegel::TestCase;
use hegel::generators as gs;

use super::*;

#[hegel::test]
fn moving_by_words_lands_on_characters_and_gets_to_the_ends(tc: TestCase) {
    let text = tc.draw(gs::text().alphabet("ab_é中😀 .,/\n").max_size(24));
    let mut offset = text.len();
    while offset > 0 {
        let before = word_before(&text, offset);
        assert!(before < offset, "{text:?}: {offset} to {before}");
        assert!(text.is_char_boundary(before));
        offset = before;
    }
    while offset < text.len() {
        let after = word_after(&text, offset);
        assert!(after > offset, "{text:?}: {offset} to {after}");
        assert!(text.is_char_boundary(after));
        offset = after;
    }
}

#[hegel::test]
fn the_word_at_any_offset_holds_it(tc: TestCase) {
    let line = tc.draw(gs::text().alphabet("ab_é中😀 .,/").max_size(24));
    for (offset, _) in line.char_indices() {
        let word = word_at(&line, offset);
        assert!(word.contains(&offset), "{line:?}: {offset} in {word:?}");
        let _ = &line[word];
    }
}
