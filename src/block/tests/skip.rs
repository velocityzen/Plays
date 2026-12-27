use std::fs;
use std::path::Path;

use gpui::{Entity, TestAppContext, VisualTestContext};
use media::chapters::Chapter;

use super::*;
use crate::files::test_folder;
use crate::player_window::PlayerWindowHandle;
use crate::settings::Save;
use crate::testing::{self, fixture};

/// A video long enough to count down.
const LONG: f64 = 100.;
/// A video a minute long or shorter: too short to count down.
const SHORT: f64 = 50.;

/// Next Episode, not counting down: past credits it ends with, or once
/// going on is called off.
const NEXT: Option<Skip> = Some(Skip::Next { countdown: None });

/// What a file's chapters hold at its end.
#[derive(Clone, Copy, Debug)]
enum Has {
    /// No chapters.
    NoCredits,
    /// Credits from 30 s before its end to 10 s before it, then a scene.
    CreditsThenAScene,
    /// Credits from 30 s before its end to it.
    CreditsToTheEnd,
    /// Credits from 30 s before its end to a hair before it, as they may
    /// end.
    CreditsNearlyToTheEnd,
}

use Has::*;

impl Has {
    /// The chapters of a file `duration` long: its story, then what it has.
    fn chapters(self, duration: f64) -> Vec<Chapter> {
        let end = match self {
            NoCredits => return Vec::new(),
            CreditsThenAScene => duration - 10.,
            CreditsToTheEnd => duration,
            CreditsNearlyToTheEnd => duration - 0.3,
        };
        let mut chapters = vec![
            chapter(0., duration - 30., "Story"),
            chapter(duration - 30., end, "Credits"),
        ];
        if end < duration {
            chapters.push(chapter(end, duration, "Scene"));
        }
        chapters
    }
}

fn chapter(start: f64, end: f64, title: &str) -> Chapter {
    Chapter {
        start,
        end,
        title: Some(title.into()),
    }
}

/// A video `duration` long with what it `has`, `left` seconds before its
/// end, `after` after it.
fn video(duration: f64, has: Has, left: f64, after: After) -> State {
    State {
        chapters: has.chapters(duration).into(),
        position: duration - left,
        duration: Some(duration),
        video: true,
        after,
        stays: false,
        countdown: true,
        loops: false,
    }
}

/// Next Episode, counting down with `left` seconds left.
fn counting(left: f64) -> Option<Skip> {
    Some(Skip::Next {
        countdown: Some(left),
    })
}

fn skip_credits(to: f64) -> Option<Skip> {
    Some(Skip::Past(Part::Credits, to))
}

/// Each row's file shows Skip as it says, and plays on once it ends, or
/// not.
#[track_caller]
fn check(rows: &[(State, Option<Skip>)], plays_on: bool) {
    for (state, skip) in rows {
        assert_eq!(state.skip(), *skip, "what Skip is, {state:?}");
        assert_eq!(state.plays_on(), plays_on, "plays on, {state:?}");
    }
}

#[test]
fn a_long_video_going_on_counts_down_to_it_over_its_last_seconds() {
    let on = |has, left| video(LONG, has, left, After::GoesOn);
    check(
        &[
            (on(NoCredits, 40.), None),
            (on(NoCredits, 12.), counting(12.)),
            (on(CreditsThenAScene, 20.), skip_credits(90.)),
            // Over the credits and the scene after, skipping both.
            (on(CreditsThenAScene, 12.), counting(12.)),
            (on(CreditsThenAScene, 5.), counting(5.)),
            (on(CreditsToTheEnd, 20.), NEXT),
            (on(CreditsToTheEnd, 12.), counting(12.)),
        ],
        true,
    );
    assert!(on(NoCredits, 40.).goes_on(), "to be called off");
}

#[test]
fn called_off_a_long_video_shows_next_episode_over_its_last_seconds_and_stays() {
    let stays = |has, left| State {
        stays: true,
        ..video(LONG, has, left, After::GoesOn)
    };
    check(
        &[
            // Before them, as it would.
            (stays(CreditsThenAScene, 20.), skip_credits(90.)),
            (stays(CreditsThenAScene, 12.), NEXT),
            (stays(CreditsToTheEnd, 12.), NEXT),
            (stays(NoCredits, 0.), NEXT),
        ],
        false,
    );
    assert!(stays(NoCredits, 12.).goes_on(), "called off");
}

#[test]
fn a_next_episode_played_only_by_hand_counts_nothing_down_but_credits_to_the_end_skip_to_it() {
    let by_hand = |has, left| video(LONG, has, left, After::ByHand);
    check(
        &[
            (by_hand(NoCredits, 12.), None),
            (by_hand(CreditsThenAScene, 12.), skip_credits(90.)),
            (by_hand(CreditsToTheEnd, 12.), NEXT),
            (by_hand(CreditsNearlyToTheEnd, 12.), NEXT),
        ],
        false,
    );
    assert!(!by_hand(NoCredits, 12.).goes_on(), "nothing to call off");
}

#[test]
fn with_nothing_next_credits_to_the_end_are_left_to_play() {
    let last = |has, left| video(LONG, has, left, After::Nothing);
    check(
        &[
            (last(NoCredits, 12.), None),
            (last(CreditsThenAScene, 12.), skip_credits(90.)),
            (last(CreditsToTheEnd, 12.), None),
            (last(CreditsNearlyToTheEnd, 12.), None),
        ],
        false,
    );
    assert!(!last(NoCredits, 12.).goes_on(), "nothing to call off");
}

#[test]
fn a_short_video_counts_nothing_down_but_plays_on() {
    let short = |has, left| video(SHORT, has, left, After::GoesOn);
    check(
        &[
            (short(NoCredits, 12.), None),
            (short(CreditsThenAScene, 12.), skip_credits(40.)),
            (short(CreditsToTheEnd, 12.), NEXT),
            // A minute long, no more.
            (video(MIN_DURATION, NoCredits, 12., After::GoesOn), None),
        ],
        true,
    );
    let called_off = State {
        stays: true,
        ..short(NoCredits, 12.)
    };
    check(&[(called_off, None)], false);
}

#[test]
fn a_sound_file_shows_no_next_episode_but_skips_credits_and_plays_on_in_a_playlist() {
    let sound = |has, left, after| State {
        video: false,
        ..video(LONG, has, left, after)
    };
    for after in [After::GoesOn, After::ByHand] {
        check(
            &[
                (sound(NoCredits, 12., after), None),
                (sound(CreditsThenAScene, 12., after), skip_credits(90.)),
                (sound(CreditsToTheEnd, 12., after), None),
                (sound(CreditsNearlyToTheEnd, 12., after), None),
                (sound(CreditsToTheEnd, 20., after), None),
            ],
            after == After::GoesOn,
        );
    }
    let called_off = State {
        stays: true,
        ..sound(NoCredits, 12., After::GoesOn)
    };
    check(&[(called_off, None)], false);
}

#[test]
fn with_the_countdown_hidden_a_video_goes_on_showing_nothing_but_credits_skip_to_it() {
    let hidden = |has, left| State {
        countdown: false,
        ..video(LONG, has, left, After::GoesOn)
    };
    check(
        &[
            (hidden(NoCredits, 12.), None),
            (hidden(NoCredits, 0.5), None),
            (hidden(CreditsThenAScene, 20.), skip_credits(90.)),
            (hidden(CreditsThenAScene, 12.), skip_credits(90.)),
            (hidden(CreditsThenAScene, 5.), None),
            (hidden(CreditsToTheEnd, 12.), NEXT),
            (hidden(CreditsNearlyToTheEnd, 12.), NEXT),
        ],
        true,
    );
    // Called off, as Stay on This File does, Next Episode shows to play
    // it by hand, as it would.
    let stays = |has, left| State {
        stays: true,
        ..hidden(has, left)
    };
    check(
        &[
            (stays(NoCredits, 12.), NEXT),
            (stays(NoCredits, 0.), NEXT),
            (stays(NoCredits, 20.), None),
        ],
        false,
    );
}

/// It starts again at its end, so nothing counts down to the next file. One
/// that can't play still gives way to it.
#[test]
fn a_video_that_loops_counts_nothing_down_but_credits_to_the_end_skip_to_the_next() {
    let loops = |has, left| State {
        loops: true,
        ..video(LONG, has, left, After::GoesOn)
    };
    check(
        &[
            (loops(NoCredits, 40.), None),
            (loops(NoCredits, 12.), None),
            (loops(NoCredits, 0.5), None),
            (loops(CreditsThenAScene, 12.), skip_credits(90.)),
            (loops(CreditsThenAScene, 5.), None),
            (loops(CreditsToTheEnd, 12.), NEXT),
            (loops(CreditsNearlyToTheEnd, 12.), NEXT),
        ],
        true,
    );
    // Called off too, it starts again all the same.
    let stays = |has, left| State {
        stays: true,
        ..loops(has, left)
    };
    check(
        &[
            (stays(NoCredits, 12.), None),
            (stays(NoCredits, 0.), None),
            (stays(CreditsToTheEnd, 12.), NEXT),
        ],
        false,
    );
}

#[test]
fn an_intro_is_skipped_past_and_one_running_to_the_end_left_to_play() {
    let with = |chapters: Vec<Chapter>| State {
        chapters: chapters.into(),
        ..video(LONG, NoCredits, 80., After::GoesOn)
    };
    let cold_open = chapter(0., 10., "Story");
    let opening = with(vec![
        cold_open.clone(),
        chapter(10., 30., "Intro"),
        chapter(30., LONG, "Story"),
    ]);
    let to_the_end = with(vec![cold_open, chapter(10., LONG, "Intro")]);
    check(
        &[
            (opening, Some(Skip::Past(Part::Intro, 30.))),
            (to_the_end, None),
        ],
        true,
    );
}

#[test]
fn its_button_says_what_it_does() {
    assert_eq!(Skip::Past(Part::Intro, 1.).label(), "Skip Intro");
    assert_eq!(Skip::Past(Part::Credits, 6.).label(), "Skip Credits");
    assert_eq!(NEXT.unwrap().label(), "Next Episode");
    assert_eq!(counting(3.).unwrap().label(), "Next Episode");
}

#[test]
fn a_playlist_goes_on_to_its_next_file_and_a_folder_to_its_next_episode_as_settings_say() {
    // A playlist plays through, whatever Settings say.
    assert_eq!(After::in_playlist(true), After::GoesOn);
    assert_eq!(After::in_playlist(false), After::Nothing);
    assert_eq!(After::in_folder(true, true), After::GoesOn);
    assert_eq!(After::in_folder(true, false), After::ByHand);
    assert_eq!(After::in_folder(false, true), After::Nothing);
    assert_eq!(After::in_folder(false, false), After::Nothing);
}

#[test]
fn a_video_over_a_minute_counts_down_its_last_15_seconds() {
    assert_eq!(last_seconds(30., 100., false), None, "not yet");
    assert_eq!(last_seconds(84.9, 100., false), None);
    assert_eq!(last_seconds(85., 100., false), counting(15.));
    assert_eq!(last_seconds(99.5, 100., false), counting(0.5));
    assert_eq!(last_seconds(100., 100., false), None, "over at its end");
    assert_eq!(
        last_seconds(50., 60., false),
        None,
        "a minute long, no more"
    );
    assert_eq!(
        last_seconds(50.5, 60.5, false),
        counting(10.),
        "a little over"
    );
    // Called off, Next Episode shows without counting, through the end.
    assert_eq!(last_seconds(85., 100., true), NEXT);
    assert_eq!(last_seconds(100., 100., true), NEXT);
    assert_eq!(last_seconds(84.9, 100., true), None);
    assert_eq!(last_seconds(55., 60., true), None);
}

#[test]
fn the_countdown_shows_whole_seconds_and_its_ring_empties() {
    assert_eq!(seconds(15.), 15);
    assert_eq!(seconds(14.2), 15, "rounded up");
    assert_eq!(seconds(3.), 3);
    assert_eq!(seconds(0.3), 1, "1 to the end");
    assert_eq!(ring(15.), 1.);
    assert_eq!(ring(7.5), 0.5);
    assert_eq!(ring(0.), 0.);
}

/// The block `window` opens `path` in, once it's open, it's known whether
/// it has a picture, and its folder is looked through.
fn opened(window: PlayerWindowHandle, path: &Path, cx: &mut VisualTestContext) -> Entity<Block> {
    let paths = vec![path.to_owned()];
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    let block = |cx: &TestAppContext| {
        window
            .read_with(cx, |player_window, _| {
                player_window.all_blocks().first().cloned()
            })
            .unwrap()
    };
    testing::wait_until(cx, |cx| {
        block(cx).is_some_and(|block| {
            block.read_with(cx, |view, _| {
                view.playback.local().info().is_some() && view.knows_neighbors()
            })
        })
    });
    block(cx).unwrap()
}

#[gpui::test]
fn only_a_video_goes_on_to_its_next_episode_in_its_folder_counting_down_as_settings_say(
    cx: &mut TestAppContext,
) {
    let folder = test_folder("sound-episodes");
    fs::create_dir_all(&folder).unwrap();
    for name in ["1.m4a", "2.m4a"] {
        fs::copy(fixture("tone.m4a"), folder.join(name)).unwrap();
    }
    let (first, _) = testing::episodes();

    let (window, mut cx) = testing::start(cx);
    let block = opened(window, &folder.join("1.m4a"), &mut cx);
    let after = |cx: &TestAppContext| {
        block.read_with(cx, |view, cx| {
            let state = view.skip_state(cx);
            (state.video, state.after)
        })
    };
    assert_eq!(after(&cx), (false, After::Nothing));

    block.update(&mut cx, |view, cx| view.play_instead(first, cx));
    testing::wait_until(&mut cx, |cx| after(cx) == (true, After::GoesOn));

    let counts =
        |cx: &TestAppContext| block.read_with(cx, |view, cx| view.skip_state(cx).countdown);
    assert!(counts(&cx), "by default");
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.next_episode_countdown = false);
    });
    assert!(!counts(&cx), "turned off");
}

#[gpui::test]
fn a_block_loops_as_it_is_set_to(cx: &mut TestAppContext) {
    let (first, _) = testing::episodes();
    let (window, mut cx) = testing::start(cx);
    let block = opened(window, &first, &mut cx);
    let loops = |cx: &TestAppContext| {
        block.read_with(cx, |view, cx| {
            let state = view.skip_state(cx);
            (state.loops, state.after)
        })
    };
    assert_eq!(loops(&cx), (false, After::GoesOn));
    for on in [true, false] {
        block.update(&mut cx, |view, cx| view.turn_loop(|_| on, cx));
        assert_eq!(loops(&cx), (on, After::GoesOn));
    }
}
