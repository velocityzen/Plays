use hegel::TestCase;
use hegel::generators as gs;

use super::*;

#[hegel::test]
fn an_additions_lines_are_its_settings_then_its_identifier(tc: TestCase) {
    let line = || gs::from_regex(r"[^\r\n]{1,20}").fullmatch(true);
    let settings = tc.draw(line());
    let identifier = tc.draw(line());
    let newline = tc.draw(gs::sampled_from(vec!["\n", "\r\n"]));
    let addition_written = format!("{settings}{newline}{identifier}{newline}");
    assert_eq!(
        addition(&addition_written),
        (Some(&*settings), Some(&*identifier))
    );
    let unset = format!("{newline}{identifier}");
    assert_eq!(addition(&unset), (None, Some(&*identifier)));
}

#[hegel::test]
fn any_addition_is_two_lines_at_most_none_empty(tc: TestCase) {
    let text = tc.draw(gs::text().max_size(40));
    let (settings, identifier) = addition(&text);
    for part in [settings, identifier].into_iter().flatten() {
        assert!(!part.is_empty() && !part.contains('\n') && !part.ends_with('\r'));
        assert!(text.contains(part));
    }
    if settings.is_none() && identifier.is_none() {
        // Its lines as an addition's are split, a CR before an LF dropped.
        let mut lines = text.split('\n').map(|line| line.trim_end_matches('\r'));
        assert!(lines.by_ref().take(2).all(str::is_empty));
    }
}

#[hegel::test]
fn private_data_is_a_header_where_it_starts_webvtt_alone_on_its_line(tc: TestCase) {
    let rest = tc.draw(gs::binary().max_size(20));
    let private = [&b"WEBVTT"[..], &rest].concat();
    let alone = matches!(rest.first(), None | Some(b' ' | b'\t' | b'\n' | b'\r'));
    assert_eq!(is_header(&private), alone);
    assert!(!is_header(&private[1..]));
    let _ = header(&private);
}
