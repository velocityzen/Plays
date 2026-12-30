use super::*;

#[test]
fn a_new_preview_plays_only_where_previews_do() {
    assert!(Start::New.plays(true));
    assert!(!Start::New.plays(false));
}

#[test]
fn a_preview_of_a_file_that_loads_again_plays_as_the_one_before_it() {
    for is_playing in [true, false] {
        let start = Start::From(Stop {
            is_playing,
            ..Stop::default()
        });
        assert_eq!(start.plays(true), is_playing);
        assert_eq!(start.plays(false), is_playing);
    }
}
