use std::path::PathBuf;

use super::*;

fn file(name: &str) -> Source {
    Source::File(PathBuf::from("/media").join(name))
}

fn of(names: &[&str]) -> Option<Playlist> {
    Playlist::new(names.iter().map(|name| file(name)).collect())
}

#[test]
fn takes_two_files_or_more() {
    assert!(of(&[]).is_none());
    assert!(of(&["a.mkv"]).is_none());
    let list = of(&["a.mkv", "b.mkv"]).unwrap();
    assert_eq!(list.counter(), "1 of 2");
    assert_eq!(list.beside(1), Some(&file("b.mkv")), "from the first");
}

#[test]
fn steps_through_its_files_in_order_and_no_further() {
    let mut list = of(&["a.mkv", "b.mkv", "c.mkv"]).unwrap();
    assert_eq!(list.beside(-1), None, "nothing before the first");
    assert_eq!(list.step(-1), None);
    assert_eq!(list.counter(), "1 of 3");

    assert_eq!(list.beside(1), Some(&file("b.mkv")));
    assert_eq!(list.counter(), "1 of 3", "looking doesn't move");
    assert_eq!(list.step(1), Some(file("b.mkv")));
    assert_eq!(list.counter(), "2 of 3");
    assert_eq!(list.step(1), Some(file("c.mkv")));
    assert_eq!(list.beside(1), None, "nothing after the last");
    assert_eq!(list.step(1), None);
    assert_eq!(list.counter(), "3 of 3");

    assert_eq!(list.beside(-1), Some(&file("b.mkv")));
    assert_eq!(list.step(-1), Some(file("b.mkv")));
    assert_eq!(list.counter(), "2 of 3");
}

#[test]
fn a_file_in_it_twice_is_stepped_to_where_it_is() {
    let mut list = of(&["a.mkv", "b.mkv", "a.mkv"]).unwrap();
    list.step(1);
    assert_eq!(list.step(1), Some(file("a.mkv")));
    assert_eq!(list.counter(), "3 of 3");
}

#[test]
fn goes_to_a_file_in_it_and_no_other() {
    let mut list = of(&["a.mkv", "b.mkv", "c.mkv"]).unwrap();
    assert!(list.go_to(&file("c.mkv")));
    assert_eq!(list.counter(), "3 of 3");
    assert!(list.go_to(&file("b.mkv")));
    assert_eq!(list.counter(), "2 of 3");
    assert!(!list.go_to(&file("d.mkv")));
    assert_eq!(list.counter(), "2 of 3", "left where it was");
}

#[test]
fn picks_any_file_in_it_and_no_other() {
    let mut list = of(&["a.mkv", "b.mkv", "c.mkv"]).unwrap();
    assert_eq!(list.play(2), Some(file("c.mkv")));
    assert_eq!(list.place(), Place::In(2));
    assert_eq!(list.play(3), None, "past its last");
    assert_eq!(list.place(), Place::In(2), "left where it was");
}

#[test]
fn the_one_playing_stays_the_one_playing_as_others_move() {
    let mut list = of(&["a.mkv", "b.mkv", "c.mkv", "d.mkv"]).unwrap();
    list.play(1);
    assert!(list.move_to(&[3], 0), "d before the rest");
    assert_eq!(list.counter(), "3 of 4", "b, after d and a");
    assert!(list.move_to(&[2], 3), "b moved itself, to the end");
    assert_eq!(list.counter(), "4 of 4");
    assert_eq!(list.beside(-1), Some(&file("c.mkv")));
    assert_eq!(
        list.sources(),
        [file("d.mkv"), file("a.mkv"), file("c.mkv"), file("b.mkv")]
    );
}

#[test]
fn moves_none_from_or_to_past_its_last() {
    let mut list = of(&["a.mkv", "b.mkv"]).unwrap();
    assert!(!list.move_to(&[2], 0));
    assert!(!list.move_to(&[0], 2));
    assert_eq!(list.sources(), [file("a.mkv"), file("b.mkv")]);
}

#[test]
fn files_added_before_the_one_playing_go_before_it() {
    let mut list = of(&["a.mkv", "b.mkv"]).unwrap();
    list.play(1);
    list.insert(1, vec![file("c.mkv"), file("d.mkv")]);
    assert_eq!(list.counter(), "4 of 4", "c and d before b");
    list.insert(9, vec![file("e.mkv")]);
    assert_eq!(
        list.beside(1),
        Some(&file("e.mkv")),
        "past its end, at its end"
    );
}

#[test]
fn after_the_one_playing_taken_out_it_goes_on_from_its_first() {
    let mut list = of(&["a.mkv", "b.mkv", "c.mkv"]).unwrap();
    list.play(1);
    assert!(list.remove(&[1]));
    assert_eq!(list.place(), Place::Out);
    assert_eq!(list.counter(), "before 1 of 2");
    assert_eq!(list.beside(1), Some(&file("a.mkv")), "not c, after it");
    assert_eq!(list.beside(-1), None);
    assert_eq!(list.step(-1), None);
    assert_eq!(list.place(), Place::Out, "left as it was");

    // Whatever is first by then.
    list.insert(0, vec![file("d.mkv")]);
    assert_eq!(list.beside(1), Some(&file("d.mkv")));
    assert!(list.move_to(&[2], 0), "c before the rest");
    assert!(list.remove(&[1]), "d");
    assert_eq!(list.place(), Place::Out);
    assert_eq!(list.step(1), Some(file("c.mkv")));
    assert_eq!(list.place(), Place::In(0), "in it again");
    assert_eq!(list.beside(1), Some(&file("a.mkv")));
}

#[test]
fn the_last_taken_out_as_it_plays_goes_on_from_the_first_too() {
    let mut list = of(&["a.mkv", "b.mkv"]).unwrap();
    list.play(1);
    assert!(list.remove(&[1]));
    assert_eq!(list.step(1), Some(file("a.mkv")));
}

#[test]
fn one_taken_out_as_it_plays_is_out_of_it_though_its_file_is_in_it_again() {
    let mut list = of(&["b.mkv", "a.mkv", "b.mkv", "c.mkv"]).unwrap();
    assert!(list.remove(&[0]));
    assert_eq!(list.place(), Place::Out);
    assert_eq!(
        list.beside(1),
        Some(&file("a.mkv")),
        "not c, after the other"
    );
}

#[test]
fn takes_out_none_past_its_last() {
    let mut list = of(&["a.mkv", "b.mkv"]).unwrap();
    assert!(!list.remove(&[2]));
    assert_eq!(list.counter(), "1 of 2");
}

#[test]
fn says_nothing_with_the_one_playing_alone_or_none_in_it() {
    let mut list = of(&["a.mkv", "b.mkv"]).unwrap();
    assert!(!list.says_nothing());
    list.remove(&[1]);
    assert!(list.says_nothing(), "a, playing, alone");
    let mut list = of(&["a.mkv", "b.mkv"]).unwrap();
    list.remove(&[0]);
    assert!(!list.says_nothing(), "b, after the one playing");
    list.remove(&[0]);
    assert!(list.says_nothing(), "none");
}

#[test]
fn several_move_together_in_their_order_to_where_the_first_goes() {
    let mut list = of(&["a.mkv", "b.mkv", "c.mkv", "d.mkv", "e.mkv"]).unwrap();
    list.play(2);
    assert!(list.move_to(&[4, 0, 3], 1), "a, d and e after b");
    assert_eq!(
        list.sources(),
        [
            file("b.mkv"),
            file("a.mkv"),
            file("d.mkv"),
            file("e.mkv"),
            file("c.mkv")
        ]
    );
    assert_eq!(list.counter(), "5 of 5", "c plays on");
    assert!(list.move_to(&[4, 4, 1], 0), "each once");
    assert_eq!(list.sources()[..2], [file("a.mkv"), file("c.mkv")]);
    assert_eq!(list.counter(), "2 of 5");
}

#[test]
fn moves_none_with_none_given_one_past_its_last_or_no_room_for_them_all() {
    let mut list = of(&["a.mkv", "b.mkv", "c.mkv"]).unwrap();
    assert!(!list.move_to(&[], 0), "none");
    assert!(!list.move_to(&[0, 3], 0), "one past its last");
    assert!(!list.move_to(&[0, 1], 2), "the second past its end");
    assert_eq!(
        list.sources(),
        [file("a.mkv"), file("b.mkv"), file("c.mkv")]
    );
    assert_eq!(list.counter(), "1 of 3");
}

#[test]
fn several_taken_out_with_the_one_playing_leave_it_playing_out_of_it() {
    let mut list = of(&["a.mkv", "b.mkv", "c.mkv", "d.mkv"]).unwrap();
    list.play(2);
    assert!(list.remove(&[3, 1, 2, 1]));
    assert_eq!(list.sources(), [file("a.mkv")]);
    assert_eq!(list.place(), Place::Out);
    assert!(!list.remove(&[0, 1]), "one past its last");
    assert!(!list.remove(&[]), "none");
    assert_eq!(list.sources(), [file("a.mkv")]);
}
