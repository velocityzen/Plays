use super::super::fitting::tests::modes;
use super::super::hooks::Fake;
use super::*;

const TV: &str = "TV";
const RATES: [f64; 5] = [60.0, 50.0, 30.0, 24.0, 23.976];

/// A TV at 60 Hz, which Plays did not change yet.
fn tv() -> Matching<Fake> {
    let matching = Matching::<Fake>::default();
    matching.system.connect(TV, modes(&RATES, 60.0));
    matching
}

fn video(frame_rate: f64) -> BTreeMap<String, Shows> {
    BTreeMap::from([(TV.to_owned(), Shows::Video(frame_rate))])
}

fn nothing() -> BTreeMap<String, Shows> {
    BTreeMap::new()
}

#[test]
fn the_screen_takes_the_rate_of_its_video_and_goes_back_after() {
    let mut matching = tv();
    matching.follow(&video(24.0));
    assert_eq!(matching.system.rate(TV), 24.0);
    matching.follow(&nothing());
    assert_eq!(matching.system.rate(TV), 60.0);
    assert!(matching.changed.is_empty());
    matching.follow(&nothing());
    assert_eq!(matching.system.sets(), 2, "back once");
}

/// The next file opens: its rate is not known at first.
#[test]
fn the_screen_waits_for_the_next_file_to_be_known() {
    let mut matching = tv();
    let opening = BTreeMap::from([(TV.to_owned(), Shows::Unknown)]);
    matching.follow(&opening);
    assert_eq!(matching.system.sets(), 0);
    matching.follow(&video(24.0));
    matching.follow(&opening);
    assert_eq!(matching.system.rate(TV), 24.0);
    matching.follow(&video(24.0));
    assert_eq!(matching.system.sets(), 1, "the same rate");
    matching.follow(&video(25.0));
    assert_eq!(matching.system.rate(TV), 50.0);
    matching.follow(&nothing());
    assert_eq!(matching.system.rate(TV), 60.0, "its first rate, not 24 Hz");
}

#[test]
fn a_video_that_moves_to_another_screen_takes_the_change_with_it() {
    let mut matching = tv();
    (matching.system).connect("Projector", modes(&[60.0, 48.0], 60.0));
    matching.follow(&video(24.0));
    matching.follow(&BTreeMap::from([(
        "Projector".to_owned(),
        Shows::Video(24.0),
    )]));
    assert_eq!(matching.system.rate(TV), 60.0);
    assert_eq!(matching.system.rate("Projector"), 48.0);
}

/// The rate that someone picks in the settings of the system stays, and is
/// what the screen goes back to from then on.
#[test]
fn a_rate_picked_by_someone_else_stays() {
    let mut matching = tv();
    matching.follow(&video(24.0));
    matching.system.pick(TV, 30.0);
    matching.follow(&nothing());
    assert_eq!(matching.system.rate(TV), 30.0);
    matching.follow(&video(24.0));
    assert_eq!(matching.system.rate(TV), 24.0);
    matching.follow(&nothing());
    assert_eq!(matching.system.rate(TV), 30.0);
}

/// A TV can list a rate that it does not show. The next best one is tried
/// then, and each refused one only once.
#[test]
fn a_rate_that_the_screen_refuses_leaves_the_next_best() {
    let mut matching = tv();
    matching.system.refuse(TV, 23.976);
    let film = 24000.0 / 1001.0;
    matching.follow(&video(film));
    assert_eq!(matching.system.rate(TV), 24.0);
    let tries = matching.system.tries();
    matching.follow(&video(film));
    assert_eq!(matching.system.tries(), tries, "not again");
    matching.follow(&nothing());
    matching.follow(&video(film));
    assert_eq!(matching.system.tries(), tries + 3, "back, and both again");
}

#[test]
fn a_screen_that_refuses_every_rate_stays_as_it_is() {
    let mut matching = tv();
    for rate in RATES {
        matching.system.refuse(TV, rate);
    }
    matching.follow(&video(24.0));
    assert_eq!(matching.system.rate(TV), 60.0);
    assert!(matching.changed.is_empty());
    assert!(matching.system.kept().is_empty());
}

#[test]
fn a_screen_that_does_not_go_back_is_tried_again() {
    let mut matching = tv();
    matching.follow(&video(24.0));
    matching.system.refuse(TV, 60.0);
    matching.follow(&nothing());
    assert_eq!(matching.system.rate(TV), 24.0);
    assert!(!matching.system.kept().is_empty(), "still to do");
    matching.system.accept(TV);
    matching.follow(&nothing());
    assert_eq!(matching.system.rate(TV), 60.0);
    assert!(matching.system.kept().is_empty());
}

/// A screen that is unplugged comes back as the system has it.
#[test]
fn a_screen_that_went_is_forgotten() {
    let mut matching = tv();
    matching.follow(&video(24.0));
    matching.system.disconnect(TV);
    matching.follow(&video(24.0));
    assert!(matching.system.kept().is_empty());
    matching.system.connect(TV, modes(&RATES, 60.0));
    matching.follow(&nothing());
    assert_eq!(matching.system.rate(TV), 60.0);
    assert_eq!(matching.system.sets(), 1);
}

/// Plays can end at any moment, so what must change back is known before the
/// screen changes, and until it is back.
#[test]
fn what_must_change_back_is_kept_before_the_change() {
    let mut matching = tv();
    matching.follow(&video(24.0));
    assert_eq!(matching.system.kept_at_set(), [true]);
    let kept = matching.system.kept().clone();
    assert_eq!(kept[TV].own.rate, 60.0);
    assert_eq!(kept[TV].set.rate, 24.0);
    matching.follow(&nothing());
    assert_eq!(matching.system.kept_at_set(), [true, true]);
    assert!(matching.system.kept().is_empty());
}

#[test]
fn all_screens_change_back_at_once_but_those_someone_else_changed() {
    let mut matching = tv();
    (matching.system).connect("Projector", modes(&[60.0, 48.0, 50.0], 60.0));
    let mut both = video(24.0);
    both.insert("Projector".into(), Shows::Video(24.0));
    matching.follow(&both);
    let kept = matching.system.kept().clone();
    matching.system.pick("Projector", 50.0);
    change_all_back(&kept, &mut matching.system);
    assert_eq!(matching.system.rate(TV), 60.0);
    assert_eq!(matching.system.rate("Projector"), 50.0);
}
