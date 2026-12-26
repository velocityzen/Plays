use std::f32::consts::FRAC_PI_4;

use gpui::{point, px, size};
use hegel::TestCase;
use hegel::generators as gs;

use super::super::cover_background::tests::cover;
use super::*;
use ui::theme::player::COVER_MIN_SIZE;

/// How long a cover takes to turn over, and parts of it.
const OVER: Duration = Duration::from_millis(400);
const QUARTER: Duration = Duration::from_millis(100);

const RED: [u8; 4] = [20, 20, 220, 255];
const GREEN: [u8; 4] = [40, 200, 40, 255];
const BLUE: [u8; 4] = [220, 40, 20, 255];

/// A cover all of `texel`: another picture each time, however alike.
fn all_of(texel: [u8; 4]) -> Arc<RenderImage> {
    Arc::new(cover(8, 8, move |_, _| texel))
}

fn ids(covers: &[Arc<RenderImage>]) -> Vec<ImageId> {
    covers.iter().map(|cover| cover.id).collect()
}

/// The cover that faces at `now`, none for what stands in for one, and how
/// far it's turned.
fn facing(turn: &CoverTurn, now: Instant) -> (Option<ImageId>, f32) {
    let (side, turned) = turn.at(now).expect("something shows");
    (side.as_ref().map(|cover| cover.id), turned)
}

/// The first cover shows at once. The next turns it over: the one before
/// turns away till it's seen from its edge, then the next comes round and
/// ends facing; the one before is let go of then, and not sooner.
#[test]
fn a_cover_turns_over_into_the_next() {
    let (red, blue, start) = (all_of(RED), all_of(BLUE), Instant::now());
    let mut turn = CoverTurn::default();
    assert!(turn.at(start).is_none() && !turn.turning(start));
    assert!(turn.follow(Some(red.clone()), start, OVER).is_empty());
    assert_eq!(facing(&turn, start), (Some(red.id), 0.));
    assert!(!turn.turning(start), "at once");

    let mut follow = |now| ids(&turn.follow(Some(blue.clone()), now, OVER));
    assert!(follow(start).is_empty());
    assert!(follow(start + 3 * QUARTER).is_empty(), "still turning");
    assert!(turn.turning(start + 3 * QUARTER));
    assert_eq!(facing(&turn, start), (Some(red.id), 0.));
    let (side, turned) = facing(&turn, start + QUARTER);
    // Slower as it sets off: an eighth of the way after a quarter.
    assert_eq!(side, Some(red.id));
    assert!((turned - PI / 8.).abs() < 1e-3, "{turned}");
    let (side, turned) = facing(&turn, start + 3 * QUARTER);
    assert_eq!(side, Some(blue.id));
    assert!((turned + PI / 8.).abs() < 1e-3, "{turned}");
    assert_eq!(facing(&turn, start + OVER), (Some(blue.id), 0.));
    assert!(!turn.turning(start + OVER));

    let gone = turn.follow(Some(blue.clone()), start + OVER, OVER);
    assert_eq!(ids(&gone), [red.id]);
    assert_eq!(ids(&turn.pictures()), [blue.id]);
}

/// With no time to take, as where motion is reduced, the next shows at
/// once, and the one before is let go of at once.
#[test]
fn with_no_time_a_cover_changes_at_once() {
    let (red, blue, now) = (all_of(RED), all_of(BLUE), Instant::now());
    let mut turn = CoverTurn::default();
    turn.follow(Some(red.clone()), now, Duration::ZERO);
    let gone = turn.follow(Some(blue.clone()), now, Duration::ZERO);
    assert_eq!(ids(&gone), [red.id]);
    assert_eq!(facing(&turn, now), (Some(blue.id), 0.));
    assert!(!turn.turning(now));
}

/// Another file with the same picture, as those of one album have, takes
/// its place with no turn; one as large with one texel changed turns.
#[test]
fn a_cover_that_looks_the_same_does_not_turn() {
    let (one, same, now) = (all_of(RED), all_of(RED), Instant::now());
    let mut turn = CoverTurn::default();
    turn.follow(Some(one.clone()), now, OVER);
    let gone = turn.follow(Some(same.clone()), now, OVER);
    assert_eq!(ids(&gone), [one.id]);
    assert!(!turn.turning(now));
    assert_eq!(facing(&turn, now), (Some(same.id), 0.));

    let speck = cover(8, 8, |x, y| if (x, y) == (7, 7) { BLUE } else { RED });
    turn.follow(Some(Arc::new(speck)), now, OVER);
    assert!(turn.turning(now));
}

/// A cover turns over into what stands in for none, and that into a cover.
/// None after none is no turn.
#[test]
fn a_cover_turns_over_into_none_and_back() {
    let (red, start) = (all_of(RED), Instant::now());
    let mut turn = CoverTurn::default();
    turn.follow(Some(red.clone()), start, OVER);
    turn.follow(None, start, OVER);
    assert_eq!(facing(&turn, start + QUARTER).0, Some(red.id));
    assert_eq!(facing(&turn, start + 3 * QUARTER).0, None);
    let done = start + OVER;
    assert_eq!(ids(&turn.follow(None, done, OVER)), [red.id]);
    assert_eq!(facing(&turn, done), (None, 0.));
    assert!(!turn.turning(done));
    turn.follow(Some(red.clone()), done, OVER);
    assert_eq!(facing(&turn, done + QUARTER).0, None);
    assert_eq!(facing(&turn, done + 3 * QUARTER).0, Some(red.id));
}

/// A third cover that comes before the second faces takes its place on the
/// back; one that comes after turns the second over. Either way what faces
/// goes on from as far as it was, and what's no longer drawn is let go of.
#[test]
fn a_cover_that_comes_midway_goes_on_from_there() {
    let covers = [RED, GREEN, BLUE].map(all_of);
    let [red, green, blue] = &covers;
    let start = Instant::now();
    for (midway, faces, gone) in [(QUARTER, red, green), (3 * QUARTER, green, red)] {
        let mut turn = CoverTurn::default();
        turn.follow(Some(red.clone()), start, OVER);
        turn.follow(Some(green.clone()), start, OVER);
        let now = start + midway;
        let before = facing(&turn, now);
        assert_eq!(before.0, Some(faces.id));
        let let_go = turn.follow(Some(blue.clone()), now, OVER);
        assert_eq!(ids(&let_go), [gone.id]);
        let after = facing(&turn, now);
        assert_eq!(after.0, before.0);
        assert!((after.1 - before.1).abs() < 1e-3, "{before:?} {after:?}");
        let done = now + 2 * OVER;
        assert_eq!(facing(&turn, done), (Some(blue.id), 0.));
        let let_go = turn.follow(Some(blue.clone()), done, OVER);
        assert_eq!(ids(&let_go), [faces.id]);
    }
}

/// Back to the file before while its cover still faces, it turns back the
/// way it came, in as much time as it came, and never shows the other.
#[test]
fn a_cover_gone_back_to_before_it_turned_away_turns_back() {
    let (red, green, again) = (all_of(RED), all_of(GREEN), all_of(RED));
    let start = Instant::now();
    let mut turn = CoverTurn::default();
    turn.follow(Some(red.clone()), start, OVER);
    turn.follow(Some(green.clone()), start, OVER);
    let now = start + QUARTER;
    let (_, turned) = facing(&turn, now);
    let mut gone = ids(&turn.follow(Some(again.clone()), now, OVER));
    gone.sort_by_key(|id| id.0);
    assert_eq!(gone, [red.id, green.id]);
    assert!(turn.turning(now));
    let (side, back) = facing(&turn, now);
    assert_eq!(side, Some(again.id));
    assert!((back - turned).abs() < 1e-3, "{turned} {back}");
    let (side, later) = facing(&turn, now + OVER / 16);
    assert_eq!(side, Some(again.id));
    assert!(later > 0. && later < back, "{later}");
    turn.follow(Some(again.clone()), now + OVER / 16, OVER);
    assert!(turn.turning(now + OVER / 16), "still on its way");
    assert_eq!(facing(&turn, now + OVER / 8), (Some(again.id), 0.));
}

/// Taken, it shows nothing, and gives both covers it drew to let go of; the
/// next shows at once.
#[test]
fn taken_it_shows_nothing() {
    let (red, blue, start) = (all_of(RED), all_of(BLUE), Instant::now());
    let mut turn = CoverTurn::default();
    turn.follow(Some(red.clone()), start, OVER);
    turn.follow(Some(blue.clone()), start, OVER);
    assert_eq!(ids(&turn.take()), [red.id, blue.id]);
    assert!(turn.at(start).is_none() && turn.take().is_empty());
    turn.follow(Some(red.clone()), start, OVER);
    assert!(!turn.turning(start));
}

/// Whatever covers come and whenever, what faces never jumps to another
/// picture but edge on, never turns past its edge, and each cover it drew
/// is let go of once, when it's drawn no more.
#[hegel::test]
fn whatever_comes_it_goes_on_from_what_shows(tc: TestCase) {
    let looks: Vec<Side> = vec![
        Some(all_of(RED)),
        Some(all_of(GREEN)),
        Some(all_of(BLUE)),
        None,
    ];
    let mut now = Instant::now();
    let mut turn = CoverTurn::default();
    turn.follow(looks[0].clone(), now, OVER);
    let changes = tc.draw(gs::integers::<usize>().min_value(1).max_value(12));
    for _ in 0..changes {
        now += Duration::from_millis(tc.draw(gs::integers::<u64>().max_value(500)));
        let (before, turned) = turn.at(now).map(|(side, by)| (side.clone(), by)).unwrap();
        let drawn = ids(&turn.pictures());
        let next = looks[tc.draw(gs::integers::<usize>().max_value(3))].clone();
        let gone = ids(&turn.follow(next, now, OVER));
        let (after, still) = turn.at(now).unwrap();
        assert!(looks_alike(&before, after), "another picture faces");
        assert!((turned - still).abs() < 1e-3, "{turned} {still}");
        assert!(still.abs() <= FRAC_PI_2 + 1e-3, "{still}");
        let kept = ids(&turn.pictures());
        for id in drawn {
            assert_ne!(gone.contains(&id), kept.contains(&id), "let go of or kept");
        }
    }
}

/// Where the corners of `room`, and its middle, show `turned` so.
fn corners(room: Bounds<Pixels>, turned: f32) -> [[f32; 2]; 5] {
    let projection = projection(room, turned);
    let at = |x: Pixels, y: Pixels| projection.apply([f32::from(x), f32::from(y)]);
    [
        at(room.left(), room.top()),
        at(room.right(), room.top()),
        at(room.left(), room.bottom()),
        at(room.right(), room.bottom()),
        at(room.center().x, room.center().y),
    ]
}

/// Facing, it shows as it is. Turned, its middle stays, its near edge is as
/// tall as it is facing, nearer the middle, and its far edge shorter; the
/// other way, it's mirrored; from its edge, it's a line.
#[test]
fn a_cover_turns_in_perspective_about_its_middle() {
    let room = Bounds::new(point(px(100.), px(40.)), size(px(200.), px(200.)));
    let near = |one: f32, other: f32| (one - other).abs() < 0.01;
    let shown = corners(room, 0.);
    for (at, expected) in shown.into_iter().zip([
        [100., 40.],
        [300., 40.],
        [100., 240.],
        [300., 240.],
        [200., 140.],
    ]) {
        assert!(
            near(at[0], expected[0]) && near(at[1], expected[1]),
            "{at:?}"
        );
    }

    // The far edge is 200 × sin 45° = 141.42 off, seen from 500: it shows
    // 500 / 641.42 = 0.7795 as large. Each edge is 100 × cos 45° = 70.71 from
    // the middle, the far one that times 0.7795 = 55.12.
    let shown = corners(room, FRAC_PI_4);
    for (at, expected) in shown.into_iter().zip([
        [129.29, 40.],
        [255.12, 62.05],
        [129.29, 240.],
        [255.12, 217.95],
        [200., 140.],
    ]) {
        assert!(
            near(at[0], expected[0]) && near(at[1], expected[1]),
            "{at:?}"
        );
    }
    let [top_left, top_right, ..] = corners(room, -FRAC_PI_4);
    assert!(near(top_left[0], 144.88) && near(top_left[1], 62.05));
    assert!(near(top_right[0], 270.71) && near(top_right[1], 40.));

    for [x, _] in corners(room, FRAC_PI_2) {
        assert!(near(x, 200.), "edge on: {x}");
    }
}

/// However far it's turned, and wherever its room is, as small as a
/// cover's gets or larger, it stays within it, so it covers nothing beside
/// it.
#[hegel::test]
fn a_cover_never_leaves_its_room(tc: TestCase) {
    let place = |tc: &TestCase| tc.draw(gs::integers::<i32>().min_value(-2000).max_value(4000));
    let (left, top) = (place(&tc) as f32, place(&tc) as f32);
    let least = f32::from(COVER_MIN_SIZE) as i32;
    let side = tc.draw(gs::integers::<i32>().min_value(least).max_value(3000)) as f32;
    let turned = tc.draw(gs::integers::<i32>().min_value(-90).max_value(90)) as f32;
    let room = Bounds::new(point(px(left), px(top)), size(px(side), px(side)));
    for [x, y] in corners(room, turned.to_radians()) {
        let within = |at: f32, from: f32| at > from - 0.1 && at < from + side + 0.1;
        assert!(within(x, left) && within(y, top), "{x}, {y} of {room:?}");
    }
}
