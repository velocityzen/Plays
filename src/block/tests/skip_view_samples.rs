//! A long video and sound put in `ignore/`.

use super::tests::{before_the_end, comes_to, file, opened, opened_before, play_out, skip_at};
use std::path::PathBuf;

use gpui::{Background, TestAppContext, VisualTestContext};

use super::*;
use crate::block::playlist::Playlist;
use crate::block::skip::{After, COUNTDOWN};
use crate::testing::{self, fixture};
use media::Source;
use media::chapters::{Chapter, Part};

#[gpui::test]
fn skipping_plays_the_next_file_while_next_episode_shows(cx: &mut TestAppContext) {
    let Some(long) = testing::long_video() else {
        return;
    };
    let next = testing::fixture("clip.mp4");
    let (window, mut cx) = testing::start(cx);
    let block = opened(window, &long, &mut cx);
    let playlist = Playlist::new(vec![Source::File(long.clone()), Source::File(next.clone())]);
    block.update(&mut cx, |view, _| view.set_playlist_as(playlist));
    let duration = block.read_with(&cx, |view, _| view.duration().expect("its length"));

    assert_eq!(
        skip_at(&block, duration - 30., &mut cx),
        None,
        "no chapters"
    );
    assert!(
        matches!(
            skip_at(&block, duration - 10., &mut cx),
            Some(Skip::Next { countdown: Some(_) })
        ),
        "as its countdown to it shows"
    );
    block.update(&mut cx, |view, cx| view.stay(cx));
    assert_eq!(
        skip_at(&block, duration - 10., &mut cx),
        Some(Skip::Next { countdown: None }),
        "and the button, once going on is called off"
    );
    block.update(&mut cx, |view, cx| view.skip(cx));
    comes_to(&block, &next, &mut cx);
}

#[gpui::test]
fn a_video_counts_down_to_the_next_file_which_its_cross_calls_off(cx: &mut TestAppContext) {
    let Some(long) = testing::long_video() else {
        return;
    };
    let next = fixture("clip.mp4");
    let (window, mut cx) = testing::start(cx);
    let block = opened_before(window, &long, &next, &mut cx);

    before_the_end(&block, COUNTDOWN + 0.5, &mut cx);
    assert!(!testing::shows(&mut cx, "skip-note"), "not yet");

    // A quarter of the way through it: 3.75 s left, 4 shown.
    before_the_end(&block, COUNTDOWN / 4., &mut cx);
    assert!(matches!(
        block.read_with(&cx, |view, cx| view.skip_now(cx)),
        Some(Skip::Next { countdown: Some(_) })
    ));
    let countdown = testing::find(&mut cx, "skip-countdown");
    let note = testing::find(&mut cx, "skip-note");
    assert!(note.contains(&countdown.center()), "on its note");
    assert!(
        countdown.right() + px(8.) <= testing::find(&mut cx, "skip").left(),
        "before its button, as far apart as buttons are"
    );
    let (text, paths) = drawn_in(countdown, &mut cx);
    assert_eq!(text, ["4"]);
    assert!(!testing::shows(&mut cx, "skip-stay"));
    // All the way round, faint, and a quarter of the way clockwise from
    // its top, bright: the top right of the ring.
    let [(round, faint), (quarter, bright)] = <[_; 2]>::try_from(paths).unwrap();
    let theme = cx.update(|window, cx| Theme::get(window, cx));
    assert_eq!((faint, bright), (theme.track.into(), theme.text.into()));
    let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.5);
    assert!(near(round.left(), countdown.left()) && near(round.right(), countdown.right()));
    assert!(near(round.top(), countdown.top()) && near(round.bottom(), countdown.bottom()));
    let middle = countdown.center();
    assert!(
        near(quarter.top(), countdown.top()) && near(quarter.right(), countdown.right()),
        "{quarter:?} from the top round to the right of {countdown:?}"
    );
    assert!(quarter.left() > middle.x - px(0.5) && quarter.bottom() < middle.y + px(0.5));

    // Hovered, a cross in place of the seconds.
    testing::hover(&mut cx, "skip-countdown");
    assert!(testing::shows(&mut cx, "skip-stay"));
    assert!(drawn_in(countdown, &mut cx).0.is_empty());
    // Clicked, it calls going on off, running the command a key or a
    // script does: the button stays, to the end.
    cx.update(|_, cx| crate::api::hooks::record(cx));
    testing::click(&mut cx, "skip-countdown");
    assert!(block.read_with(&cx, |view, _| view.stays()));
    let id = block.read_with(&cx, |view, _| view.id().to_string());
    assert_eq!(
        cx.update(|_, cx| crate::api::hooks::recorded(cx)),
        [crate::api::Invocation::new("block.playback.stay").on_block(&id)]
    );
    assert!(!testing::shows(&mut cx, "skip-countdown"));
    assert!(play_out(&block, &mut cx), "it plays out");
    assert_eq!(file(&block, &cx), long, "and stays");
    assert!(testing::shows(&mut cx, "skip"));

    // The button plays the next by hand, which counts down again.
    testing::click(&mut cx, "skip");
    comes_to(&block, &next, &mut cx);
    assert!(!block.read_with(&cx, |view, _| view.stays()));
}

#[gpui::test]
fn the_countdown_goes_while_loop_is_on_and_comes_back_after(cx: &mut TestAppContext) {
    let Some(long) = testing::long_video() else {
        return;
    };
    let (window, mut cx) = testing::start(cx);
    let block = opened_before(window, &long, &fixture("clip.mp4"), &mut cx);
    before_the_end(&block, 10., &mut cx);
    assert!(testing::shows(&mut cx, "skip-countdown"));

    let turn = |on, cx: &mut VisualTestContext| {
        block.update(cx, |view, cx| view.turn_loop(|_| on, cx));
        cx.run_until_parked();
    };
    turn(true, &mut cx);
    assert!(!testing::shows(&mut cx, "skip-note"), "it starts again");
    turn(false, &mut cx);
    assert!(testing::shows(&mut cx, "skip-countdown"), "it goes on");

    // Looping, it plays through its end, and stays the file that plays.
    turn(true, &mut cx);
    assert!(!play_out(&block, &mut cx), "it doesn't end");
    assert_eq!(file(&block, &cx), long);
}

#[gpui::test]
fn the_next_episode_button_plays_it_while_counting_down(cx: &mut TestAppContext) {
    let Some(long) = testing::long_video() else {
        return;
    };
    let next = fixture("clip.mp4");
    let (window, mut cx) = testing::start(cx);
    let block = opened_before(window, &long, &next, &mut cx);
    before_the_end(&block, 10., &mut cx);
    testing::click(&mut cx, "skip");
    comes_to(&block, &next, &mut cx);
}

#[gpui::test]
fn the_countdown_shows_in_place_of_skip_credits_and_skipping_follows_it(cx: &mut TestAppContext) {
    let Some(long) = testing::long_video() else {
        return;
    };
    let next = fixture("clip.mp4");
    let (window, mut cx) = testing::start(cx);
    let block = opened_before(window, &long, &next, &mut cx);
    // Credits from 25 s before its end to 5 s before it, a scene after.
    let duration = block.read_with(&cx, |view, _| view.duration().expect("its length"));
    let chapter = |start: f64, end: f64, title: &str| Chapter {
        start,
        end,
        title: Some(title.into()),
    };
    block.read_with(&cx, |view, _| {
        view.player().set_chapters(vec![
            chapter(0., duration - 25., "Story"),
            chapter(duration - 25., duration - 5., "Credits"),
            chapter(duration - 5., duration, "Scene"),
        ]);
    });
    let skip_now = |cx: &VisualTestContext| block.read_with(cx, |view, cx| view.skip_now(cx));

    // In the credits, before the countdown: Skip Credits.
    before_the_end(&block, 20., &mut cx);
    assert!(
        matches!(skip_now(&cx), Some(Skip::Past(Part::Credits, to)) if to == duration - 5.),
        "{:?}",
        skip_now(&cx)
    );
    assert!(testing::shows(&mut cx, "skip"));
    assert!(!testing::shows(&mut cx, "skip-countdown"));

    // Still in them, counting down: Next Episode in its place, and
    // skipping plays the next file, not the scene after them.
    before_the_end(&block, 10., &mut cx);
    assert!(testing::shows(&mut cx, "skip-countdown"));
    assert!(matches!(
        skip_now(&cx),
        Some(Skip::Next { countdown: Some(_) })
    ));
    block.update(&mut cx, |view, cx| view.skip(cx));
    comes_to(&block, &next, &mut cx);
}

#[gpui::test]
fn a_video_with_nothing_next_counts_nothing_down(cx: &mut TestAppContext) {
    let Some(long) = testing::long_video() else {
        return;
    };
    let (window, mut cx) = testing::start(cx);
    let block = opened_before(window, &fixture("clip.mp4"), &long, &mut cx);
    block.update(&mut cx, |view, cx| view.open_next_episode(cx));
    comes_to(&block, &long, &mut cx);
    before_the_end(&block, 5., &mut cx);
    assert_eq!(
        block.read_with(&cx, |view, cx| view.skip_now(cx)),
        None,
        "last in its playlist"
    );
    assert!(!testing::shows(&mut cx, "skip-note"));
}

#[gpui::test]
fn a_sound_file_counts_nothing_down(cx: &mut TestAppContext) {
    let (Some(sound), Some(long)) = (long_sound(), testing::long_video()) else {
        return;
    };
    let (window, mut cx) = testing::start(cx);
    let block = opened_before(window, &sound, &long, &mut cx);
    before_the_end(&block, 5., &mut cx);
    assert_eq!(
        block.read_with(&cx, |view, cx| view.skip_state(cx).after),
        After::GoesOn
    );
    assert_eq!(block.read_with(&cx, |view, cx| view.skip_now(cx)), None);
}

/// A sound file over a minute long, where it's been put in `ignore/`.
fn long_sound() -> Option<PathBuf> {
    testing::ignored("01 Рэп больше не кал.m4a")
}

/// What's drawn within `area`: the text, and the paths, with their colors.
fn drawn_in(
    area: Bounds<Pixels>,
    cx: &mut VisualTestContext,
) -> (Vec<String>, Vec<(Bounds<Pixels>, Background)>) {
    let within = |bounds: &Bounds<Pixels>| area.contains(&bounds.center());
    let text = testing::painted(cx)
        .into_iter()
        .filter(|(_, bounds)| within(bounds))
        .map(|(text, _)| text.to_string())
        .collect();
    let paths = cx
        .update(|window, _| window.painted_paths())
        .into_iter()
        .filter(|(bounds, _)| within(bounds))
        .collect();
    (text, paths)
}
