use super::*;

/// What's out, as `F` for a frame and `|` for a run's end.
fn out(runs: &mut Runs) -> String {
    std::iter::from_fn(|| runs.take())
        .map(|out| match out {
            Out::Frame(_) => 'F',
            Out::Ended => '|',
        })
        .collect()
}

#[test]
fn a_run_of_its_own_waits_for_none_and_ends_after_its_frames() {
    let mut runs = Runs::default();
    assert!(runs.is_empty() && !runs.at_twin());
    assert_eq!(out(&mut runs), "");
    runs.start(false);
    runs.hold(frame::Video::empty());
    runs.hold(frame::Video::empty());
    assert_eq!(out(&mut runs), "FF", "still taking packets");
    assert!(!runs.is_empty());
    runs.hold(frame::Video::empty());
    runs.end_own();
    assert!(!runs.all_out(), "held");
    assert_eq!(out(&mut runs), "F|");
    assert!(runs.is_empty() && runs.all_out());
}

#[test]
fn a_run_is_ended_once_and_only_by_whose_it_is() {
    let mut runs = Runs::default();
    runs.end_own();
    runs.end_twins();
    assert!(runs.held.is_empty() && runs.twin.is_none(), "none given");
    runs.start(false);
    runs.end_twins();
    assert_eq!(runs.last().map(|run| run.open), Some(true), "its own");
    runs.end_own();
    runs.end_own();
    assert_eq!(out(&mut runs), "|");
}

/// What the second decoder was given is passed over, and its own decodes
/// every run from then on.
#[test]
fn with_its_second_decoder_gone_a_run_of_that_is_over_at_once() {
    let mut runs = Runs::default();
    assert!(!runs.ready(|| None), "none to be had");
    assert!(runs.is_lost());
    assert!(!runs.ready(|| unreachable!("asked for again")));
    runs.start(true);
    assert!(runs.at_twin());
    assert_eq!(runs.takes(), Some(true), "passed over");
    runs.end_twins();
    runs.start(false);
    runs.hold(frame::Video::empty());
    assert_eq!(out(&mut runs), "|F");
}

#[test]
fn it_decodes_alone_again_once_its_own_run_is_all_thats_left() {
    let mut runs = Runs::default();
    assert!(!runs.is_own_alone(), "none given out");
    runs.start(true);
    assert!(!runs.is_own_alone(), "the second's");
    runs.end_twins();
    runs.start(false);
    assert!(!runs.is_own_alone(), "the second's is left");
    assert_eq!(out(&mut runs), "|");
    assert!(runs.is_own_alone());
    assert_eq!(runs.takes(), None, "as its frames have room");
    runs.hold(frame::Video::empty());
    assert!(!runs.is_own_alone(), "one held");
    runs.clear();
    assert!(runs.is_empty() && runs.held.is_empty());
}
