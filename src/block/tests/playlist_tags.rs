use super::*;
use crate::testing::fixture;

fn file(name: &str) -> Source {
    Source::File(Path::new("/media").join(name))
}

#[test]
fn files_shown_are_read_in_order_each_once() {
    let mut tags = RowTags::default();
    let shown = [file("a"), file("b"), file("a")];
    assert!(tags.want(shown.iter()), "to start reading");
    assert!(!tags.want(shown.iter()), "reading already");
    assert_eq!(tags.next(), Some("/media/a".into()));
    tags.note(file("a"), Tags::titled("A"));
    assert_eq!(tags.next(), Some("/media/b".into()));
    tags.note(file("b"), Tags::default());
    assert_eq!(tags.next(), None, "a is known by now");
    assert_eq!(tags.of(&file("a")), Tags::titled("A"));
    assert_eq!(tags.of(&file("b")), Tags::default());

    assert!(
        !tags.want(shown.iter()),
        "all known, one that says nothing too"
    );
    assert!(tags.want([file("c")].iter()), "to start again");
}

#[test]
fn files_scrolled_past_arent_read() {
    let mut tags = RowTags::default();
    assert!(tags.want([file("a"), file("b"), file("c")].iter()));
    assert_eq!(tags.next(), Some("/media/a".into()));
    assert!(
        !tags.want([file("y"), file("z")].iter()),
        "it goes on to them"
    );
    tags.note(file("a"), Tags::default());
    assert_eq!(tags.next(), Some("/media/y".into()));
}

#[test]
fn a_stream_isnt_read_but_says_what_it_plays() {
    let mut tags = RowTags::default();
    let stream = Source::Url("https://example.com/live".into());
    assert!(!tags.want([stream.clone()].iter()));
    assert_eq!(tags.next(), None);
    assert_eq!(tags.of(&stream), Tags::default());
    tags.note(stream.clone(), Tags::titled("Live"));
    assert_eq!(tags.of(&stream), Tags::titled("Live"));
}

#[test]
fn a_file_that_cant_be_read_says_nothing() {
    assert_eq!(read(&fixture("tune.flac")).title.as_deref(), Some("Tone"));
    assert_eq!(read(Path::new("/nowhere/gone.flac")), Tags::default());
}
