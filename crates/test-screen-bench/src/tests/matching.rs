use super::*;
use crate::thumb::{CELLS, COLUMNS};

/// A thumbnail whose cells `cell` gives, by row and column.
fn thumb(cell: impl Fn(usize, usize) -> u8) -> Thumb {
    let mut cells = [0; CELLS];
    for (index, value) in cells.iter_mut().enumerate() {
        *value = cell(index / COLUMNS, index % COLUMNS);
    }
    Thumb(cells)
}

/// Frames that each differ: a stripe at a different column.
fn frames() -> Vec<Thumb> {
    (0..COLUMNS)
        .map(|stripe| {
            thumb(|row, column| {
                if column == stripe {
                    200
                } else {
                    20 + row as u8
                }
            })
        })
        .collect()
}

#[test]
fn each_frame_is_found() {
    let frames = frames();
    let matcher = Matcher::new(&frames);
    for (index, frame) in frames.iter().enumerate() {
        assert_eq!(matcher.frame(frame), Some(index));
    }
}

#[test]
fn brighter_or_flatter_is_still_the_same_frame() {
    let frames = frames();
    let matcher = Matcher::new(&frames);
    let shown = thumb(|row, column| {
        let original = frames[5].0[row * COLUMNS + column];
        (f32::from(original) * 0.7 + 40.0) as u8
    });
    let found = matcher.best(&shown).unwrap();
    assert_eq!(found.frame, 5);
    assert!(found.score > 0.99, "{}", found.score);
}

#[test]
fn what_is_drawn_over_the_top_and_bottom_is_left_out() {
    let frames = frames();
    let matcher = Matcher::new(&frames);
    let shown = thumb(|row, column| match row {
        0 | 1 | 7 | 8 => 255,
        _ => frames[9].0[row * COLUMNS + column],
    });
    assert_eq!(matcher.frame(&shown), Some(9));
}

#[test]
fn a_flat_picture_matches_nothing() {
    let matcher = Matcher::new(&frames());
    assert_eq!(matcher.best(&thumb(|_, _| 0)), None);
    assert_eq!(matcher.frame(&thumb(|_, _| 128)), None);
}

#[test]
fn a_picture_unlike_every_frame_matches_none() {
    let frames = frames();
    let matcher = Matcher::new(&frames);
    let negative = thumb(|row, column| 255 - frames[3].0[row * COLUMNS + column]);
    assert!(matcher.best(&negative).unwrap().score < MATCHED);
    assert_eq!(matcher.frame(&negative), None);
}

#[test]
fn flat_frames_are_never_matched() {
    let flat = [thumb(|_, _| 0), thumb(|_, _| 255)];
    let matcher = Matcher::new(&flat);
    assert_eq!(matcher.frame(&frames()[0]), None);
}

#[test]
fn of_frames_alike_the_first_is_taken() {
    let frames = frames();
    let matcher = Matcher::new([&frames[2], &frames[4], &frames[4]]);
    assert_eq!(matcher.frame(&frames[4]), Some(1));
}

#[test]
fn no_frames_match_nothing() {
    let matcher = Matcher::new(&[]);
    assert_eq!(matcher.best(&frames()[0]), None);
}

/// Frames 0, 1 and 2, then the same again, as a clip that loops.
fn looping() -> (Vec<Thumb>, Matcher) {
    let frames = frames();
    let shown = vec![frames[0].clone(), frames[1].clone(), frames[2].clone()];
    let matcher = Matcher::new(shown.iter().chain(&shown));
    (shown, matcher)
}

#[test]
fn of_frames_alike_the_one_nearest_where_its_expected_is_taken() {
    let (shown, matcher) = looping();
    assert_eq!(matcher.frame_near(&shown[0], None, Some(4)), Some(3));
    assert_eq!(matcher.frame_near(&shown[0], None, Some(1)), Some(0));
    assert_eq!(matcher.frame_near(&shown[0], Some(5), None), Some(3));
    assert_eq!(matcher.frame_near(&shown[0], None, None), Some(0));
}

#[test]
fn a_picture_still_the_frame_before_stays_it() {
    let (shown, matcher) = looping();
    assert_eq!(matcher.frame_near(&shown[0], Some(0), Some(4)), Some(0));
    assert_eq!(matcher.frame_near(&shown[1], Some(0), Some(5)), Some(4));
}

#[test]
fn what_matches_nothing_matches_nothing_where_it_was_expected() {
    let (shown, matcher) = looping();
    let negative = thumb(|row, column| 255 - shown[1].0[row * COLUMNS + column]);
    assert_eq!(matcher.frame_near(&negative, Some(1), Some(1)), None);
    assert_eq!(matcher.frame_near(&thumb(|_, _| 9), Some(1), Some(1)), None);
}

#[test]
fn pictures_followed_play_on_into_the_loop() {
    let (shown, matcher) = looping();
    let taken: Vec<(f64, Thumb)> = [0, 1, 2, 0, 1]
        .iter()
        .enumerate()
        .map(|(time, &frame)| (time as f64, shown[frame].clone()))
        .collect();
    let frames: Vec<_> = follow(&taken, &matcher, |_| None)
        .iter()
        .map(|shown| shown.frame)
        .collect();
    assert_eq!(frames, [Some(0), Some(1), Some(2), Some(3), Some(4)]);
}

#[test]
fn pictures_followed_go_where_theyre_expected() {
    let (shown, matcher) = looping();
    let taken = [
        (0.0, shown[2].clone()),
        (1.0, shown[0].clone()),
        (2.0, shown[1].clone()),
    ];
    let expected = |time: f64| (time >= 1.0).then_some(Expected::Frame(0));
    let frames: Vec<_> = follow(&taken, &matcher, expected)
        .iter()
        .map(|shown| shown.frame)
        .collect();
    assert_eq!(frames, [Some(2), Some(0), Some(1)]);
}

#[test]
fn a_picture_unchanged_when_another_frame_is_expected_is_no_change() {
    let (shown, matcher) = looping();
    // Paused on frame 0; a click is expected to land near frame 4.
    let taken = [
        (0.0, shown[0].clone()),
        (1.0, shown[0].clone()),
        (2.0, shown[1].clone()),
    ];
    let expected = |time: f64| (time >= 0.5).then_some(Expected::Frame(4));
    let frames: Vec<_> = follow(&taken, &matcher, expected)
        .iter()
        .map(|shown| shown.frame)
        .collect();
    assert_eq!(frames, [Some(0), Some(0), Some(4)]);
}

#[test]
fn a_picture_matching_nothing_leaves_the_last_to_follow_from() {
    let (shown, matcher) = looping();
    let taken = [
        (0.0, shown[1].clone()),
        (1.0, shown[2].clone()),
        (2.0, thumb(|_, _| 0)),
        (3.0, shown[0].clone()),
    ];
    let frames: Vec<_> = follow(&taken, &matcher, |_| None)
        .iter()
        .map(|shown| shown.frame)
        .collect();
    assert_eq!(frames, [Some(1), Some(2), None, Some(3)]);
}

/// Frames 0 to 5, 2 and 3 alike, as frames played in a still stretch are.
fn still_stretch() -> (Vec<Thumb>, Matcher) {
    let frames = frames();
    let played = vec![
        frames[0].clone(),
        frames[1].clone(),
        frames[2].clone(),
        frames[2].clone(),
        frames[3].clone(),
        frames[4].clone(),
    ];
    let matcher = Matcher::new(&played);
    (played, matcher)
}

#[test]
fn playing_through_frames_alike_each_is_taken_as_it_comes() {
    let (played, matcher) = still_stretch();
    let taken: Vec<(f64, Thumb)> = played
        .iter()
        .enumerate()
        .map(|(frame, thumb)| (frame as f64 * 0.1, thumb.clone()))
        .collect();
    let frames: Vec<_> = follow(&taken, &matcher, |_| Some(Expected::Moving(10.0)))
        .iter()
        .map(|shown| shown.frame)
        .collect();
    assert_eq!(
        frames,
        [Some(0), Some(1), Some(2), Some(3), Some(4), Some(5)]
    );
    // Taken for the last where it looks like it, the stretch would show
    // one frame twice and pass the next over.
    let frames: Vec<_> = follow(&taken, &matcher, |_| None)
        .iter()
        .map(|shown| shown.frame)
        .collect();
    assert_eq!(
        frames,
        [Some(0), Some(1), Some(2), Some(2), Some(4), Some(5)]
    );
}

#[test]
fn playing_a_picture_unlike_where_its_due_is_the_frame_it_is() {
    let (played, matcher) = still_stretch();
    // Stuck on frame 1 for half a second, then on to 4.
    let taken = [
        (0.0, played[1].clone()),
        (0.1, played[1].clone()),
        (0.5, played[1].clone()),
        (0.6, played[4].clone()),
    ];
    let frames: Vec<_> = follow(&taken, &matcher, |_| Some(Expected::Moving(10.0)))
        .iter()
        .map(|shown| shown.frame)
        .collect();
    assert_eq!(frames, [Some(1), Some(1), Some(1), Some(4)]);
}

#[test]
fn playing_from_nothing_matched_takes_the_best() {
    let (played, matcher) = still_stretch();
    let taken = [(0.0, thumb(|_, _| 0)), (0.1, played[3].clone())];
    let frames: Vec<_> = follow(&taken, &matcher, |_| Some(Expected::Moving(10.0)))
        .iter()
        .map(|shown| shown.frame)
        .collect();
    assert_eq!(frames, [None, Some(2)]);
}

/// A still shot: the same picture but for one cell a little brighter in
/// each frame, `brighter` than the rest.
fn still(frame: usize, brighter: u8) -> Thumb {
    thumb(|row, column| {
        let cell = if column == 5 {
            200
        } else {
            20 + 10 * row as u8
        };
        if row == 3 && column == 8 + frame {
            cell + brighter
        } else {
            cell
        }
    })
}

#[test]
fn playing_through_a_still_shot_the_frame_due_is_taken_though_another_correlates_better() {
    let frames = frames();
    let shot: Vec<Thumb> = (0..4).map(|frame| still(frame, 4)).collect();
    let clip = [
        &frames[1],
        &shot[0],
        &shot[1],
        &shot[2],
        &shot[3],
        &frames[12],
    ];
    let matcher = Matcher::new(clip);
    // A picture of the shot's last frame, as a player's scaling has it.
    let picture = still(3, 120);
    let best = matcher.best(&picture).unwrap();
    assert_eq!(best.frame, 4);
    let second = vector(&picture).map(|picture| dot(&picture, &matcher.vectors[2]));
    assert!(
        best.score - second.unwrap() > ALIKE,
        "too alike to tell the shot's frames apart"
    );
    assert!(looks_like(&shot[1], &shot[3]));
    // Playing, it's taken for the frame due among those like it.
    assert_eq!(matcher.frame_moving(&picture, Some(2)), Some(2));
    assert_eq!(matcher.frame_moving(&picture, Some(9)), Some(4));
    assert_eq!(matcher.frame_moving(&picture, None), Some(4));
    // Not playing, for the one it correlates with best.
    assert_eq!(matcher.frame_near(&picture, None, Some(2)), Some(4));
}

#[test]
fn playing_through_frames_that_move_a_little_each_is_taken_as_it_comes() {
    // Each frame a little unlike the one before, correlating 0.9987, as
    // frames of a busy shot do: told apart all the same.
    let shot: Vec<Thumb> = (0..4).map(|frame| still(frame, 12)).collect();
    assert!(!looks_like(&shot[0], &shot[1]));
    let matcher = Matcher::new(&shot);
    // Each frame up four refreshes at 120 Hz, as 30 frames a second are.
    let taken: Vec<(f64, Thumb)> = (0..16)
        .map(|refresh| (refresh as f64 / 120.0, shot[refresh / 4].clone()))
        .collect();
    let frames: Vec<_> = follow(&taken, &matcher, |_| Some(Expected::Moving(30.0)))
        .iter()
        .map(|shown| shown.frame)
        .collect();
    let expected: Vec<_> = (0..16).map(|refresh| Some(refresh / 4)).collect();
    assert_eq!(frames, expected);
    // Not playing, a picture of the next frame isn't taken for the last.
    assert_eq!(matcher.frame_near(&shot[1], Some(0), None), Some(1));
}

#[test]
fn playing_a_picture_like_no_frame_due_is_the_frame_it_is() {
    let frames = frames();
    let shot: Vec<Thumb> = (0..4).map(|frame| still(frame, 4)).collect();
    let matcher = Matcher::new([&frames[1], &shot[0], &shot[1], &frames[12]]);
    assert_eq!(matcher.frame_moving(&frames[12], Some(1)), Some(3));
    assert_eq!(matcher.frame_moving(&frames[1], Some(2)), Some(0));
    assert_eq!(matcher.frame_moving(&thumb(|_, _| 7), Some(2)), None);
    let negative = thumb(|row, column| 255 - frames[12].0[row * COLUMNS + column]);
    assert_eq!(matcher.frame_moving(&negative, Some(3)), None);
}

#[test]
fn frames_look_alike_only_as_much_as_pictures_cant_be_told_apart() {
    let frames = frames();
    assert!(looks_like(&frames[3], &frames[3]));
    assert!(looks_like(&still(0, 4), &still(2, 4)));
    assert!(!looks_like(&still(0, 60), &still(2, 60)));
    assert!(!looks_like(&frames[3], &frames[4]));
    assert!(looks_like(&thumb(|_, _| 0), &thumb(|_, _| 90)));
    assert!(!looks_like(&thumb(|_, _| 0), &frames[3]));
}
