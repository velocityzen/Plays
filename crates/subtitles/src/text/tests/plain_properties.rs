use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::cue::properties::assert_well_formed;

/// The words in `text`.
fn words(text: &str) -> Vec<&str> {
    text.split_whitespace().collect()
}

#[hegel::test]
fn plain_text_keeps_its_words_unstyled(tc: TestCase) {
    let source = tc.draw(gs::text());
    match parse_plain(&source) {
        Some(text) => {
            assert_well_formed(&text);
            for line in text.text.split('\n') {
                assert!(!line.is_empty() && line.trim() == line, "{line:?}");
            }
            assert!(text.spans.iter().all(|span| !span.italic && !span.bold));
            assert_eq!(words(&text.text), words(&source));
        }
        None => assert!(source.trim().is_empty()),
    }
}
