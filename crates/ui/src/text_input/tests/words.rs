use super::*;

const TEXT: &str = "one, two  (three)";

#[test]
fn goes_to_the_start_of_the_word_before() {
    assert_eq!(word_before(TEXT, TEXT.len()), 11, "past the bracket");
    assert_eq!(word_before(TEXT, 13), 11, "the one it's in");
    assert_eq!(word_before(TEXT, 11), 5);
    assert_eq!(word_before(TEXT, 5), 0, "past the comma");
    assert_eq!(word_before(TEXT, 0), 0);
    assert_eq!(word_before(" . ", 3), 0, "no word there");
    assert_eq!(word_before("", 0), 0);
}

#[test]
fn goes_to_the_end_of_the_word_after() {
    assert_eq!(word_after(TEXT, 0), 3);
    assert_eq!(word_after(TEXT, 1), 3, "the one it's in");
    assert_eq!(word_after(TEXT, 3), 8, "past the comma");
    assert_eq!(word_after(TEXT, 8), 16);
    assert_eq!(word_after(TEXT, 16), TEXT.len(), "no word there");
    assert_eq!(word_after("", 0), 0);
}

#[test]
fn takes_the_word_or_the_sign_clicked() {
    assert_eq!(word_at(TEXT, 6), 5..8);
    assert_eq!(word_at(TEXT, 5), 5..8, "at its start");
    assert_eq!(word_at(TEXT, 3), 3..4, "a comma");
    assert_eq!(word_at("one", 3), 0..3, "past the line's end, the last");
    assert_eq!(word_at("", 0), 0..0);
}
