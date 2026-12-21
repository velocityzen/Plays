use hegel::TestCase;
use hegel::generators::{self as gs, Generator};

use super::*;

/// Every run and link in `text` is in it, on characters, in order.
fn holds(text: &Text) {
    let mut after = 0;
    for (range, _) in &text.runs {
        assert!(
            range.start >= after && range.start < range.end && range.end <= text.text.len(),
            "{text:?}"
        );
        assert!(
            text.text.is_char_boundary(range.start) && text.text.is_char_boundary(range.end),
            "{text:?}"
        );
        after = range.end;
    }
    let mut after = 0;
    for (range, url) in &text.links {
        // Only a page's that opens.
        assert!(
            url::Url::parse(url).is_ok_and(|url| url.scheme() == "https"),
            "{url}"
        );
        assert!(
            range.start >= after && range.start < range.end && range.end <= text.text.len(),
            "{text:?}"
        );
        assert!(
            text.text.is_char_boundary(range.start) && text.text.is_char_boundary(range.end),
            "{text:?}"
        );
        after = range.end;
    }
}

#[hegel::test]
fn whatever_is_written_parses_to_runs_in_its_text(tc: TestCase) {
    // Bits of markdown's marks, and of links, to pages that open and that
    // don't, run together.
    let piece = hegel::one_of!(
        gs::text().alphabet("ab é*_~`[]()#>-1. \n!<>/").max_size(20),
        gs::sampled_from(vec!["](https://a.b/x)", "<https://a.b>", "](http://a)"])
            .map(str::to_owned),
    );
    let markdown = tc.draw(gs::vecs(piece).max_size(20)).concat();
    for block in parse(&markdown) {
        match block {
            Block::Heading(level, text) => {
                assert!((1..=6).contains(&level));
                holds(&text);
            }
            Block::Paragraph(text) | Block::Quote(text) | Block::Item { text, .. } => {
                assert!(!text.text.is_empty());
                holds(&text);
            }
            Block::Code(_) | Block::Rule => {}
        }
    }
}
