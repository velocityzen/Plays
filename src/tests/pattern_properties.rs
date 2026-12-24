use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Text that a pattern may have between its tags, brackets among it.
const TEXTS: [&str; 10] = [" ", " – ", ".", "(", ")", "[", "]", "{", "}", "é"];

/// A pattern of tags and text, or any text at all.
fn pattern(tc: &TestCase) -> String {
    if tc.draw(gs::integers::<u8>().max_value(9)) == 0 {
        return tc.draw(gs::text().max_size(40));
    }
    let count = tc.draw(gs::integers::<usize>().max_value(14));
    (0..count)
        .map(|_| {
            if tc.draw(gs::booleans()) {
                let (_, name) = tc.draw(gs::sampled_from(Tag::ALL.to_vec()));
                format!("{{{name}}}")
            } else {
                tc.draw(gs::sampled_from(TEXTS.to_vec())).to_owned()
            }
        })
        .collect()
}

/// What a file says: each tag there or not, in words no pattern has.
fn said(tc: &TestCase) -> Tags {
    let word = |word: &str| tc.draw(gs::booleans()).then(|| word.to_owned());
    let number = |number| tc.draw(gs::booleans()).then_some(number);
    Tags {
        title: word("Song"),
        artist: word("Band"),
        album: word("Record"),
        album_artist: word("Many"),
        track: number(7),
        disc: number(2),
        year: number(1998),
    }
}

/// Whatever the pattern, a line has text, in no more room than it needs,
/// says what the file does and only that, and names the file somewhere.
#[hegel::test(test_cases = 1000)]
fn a_line_says_what_the_file_does_and_no_more(tc: TestCase) {
    let (pattern, tags) = (pattern(&tc), said(&tc));
    let source = Source::File("/media/clip.mp4".into());
    let line = Pattern::new(&pattern).line(&source, &tags);
    let whole = text(&line);
    assert!(!whole.is_empty(), "{pattern:?}");
    assert_eq!(whole.trim(), whole, "{pattern:?}");
    assert!(line.iter().any(|run| run.names), "{pattern:?}");
    for (tag, name) in Tag::ALL {
        let Some(said) = tag.said(&tags, "clip.mp4") else {
            continue;
        };
        if pattern.contains(&format!("{{{name}}}")) {
            assert!(whole.contains(&said), "{pattern:?} says {said}: {whole:?}");
        }
    }
}

/// With all of it said, all of the pattern shows, each tag in its place.
#[hegel::test(test_cases = 1000)]
fn a_file_that_says_everything_shows_all_of_the_pattern(tc: TestCase) {
    let pattern = pattern(&tc);
    let tags = Tags {
        title: Some("Song".into()),
        artist: Some("Band".into()),
        album: Some("Record".into()),
        album_artist: Some("Many".into()),
        track: Some(7),
        disc: Some(2),
        year: Some(1998),
    };
    let mut whole = fitted(&pattern);
    for (tag, name) in Tag::ALL {
        whole = whole.replace(
            &format!("{{{name}}}"),
            &tag.said(&tags, "clip.mp4").unwrap(),
        );
    }
    let says_some = Tag::ALL
        .iter()
        .any(|(_, name)| pattern.contains(&format!("{{{name}}}")));
    tc.assume(says_some);
    let source = Source::File("/media/clip.mp4".into());
    let line = Pattern::new(&pattern).line(&source, &tags);
    assert_eq!(text(&line), whole.trim(), "{pattern:?}");
}

/// Settings take a pattern fitted once as it is.
#[hegel::test(test_cases = 300)]
fn a_pattern_fitted_is_fitted_again_as_it_is(tc: TestCase) {
    let typed = tc.draw(gs::text().max_size(MOST_IN_A_PATTERN * 2));
    let once = fitted(&typed);
    assert!(once.chars().count() <= MOST_IN_A_PATTERN);
    assert_eq!(fitted(&once), once);
}
