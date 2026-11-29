use std::path::{Path, PathBuf};

use gpui::{Background, Bounds, Entity, Pixels, TestAppContext, VisualTestContext, WindowHandle};
use serde_json::json;

use super::*;
use crate::api::{self, Invocation, Target};
use crate::media::Source;
use crate::media::chapters::{Chapter, Part};
use crate::ui::player::osd::Osd;
use crate::ui::player::skip::Skip;
use crate::ui::testing::{self, fixture};
use crate::ui::workspace::Workspace;

/// A sound file over a minute long, where it's been put in `ignore/`.
fn long_sound() -> Option<PathBuf> {
    testing::ignored("01 Рэп больше не кал.m4a")
}

/// The block `window` opens `first` in, paused at its start, `then` after
/// it in its playlist.
fn opened_before(
    window: WindowHandle<Workspace>,
    first: &Path,
    then: &Path,
    cx: &mut VisualTestContext,
) -> Entity<PlayerView> {
    let paths = vec![first.to_owned()];
    window
        .update(cx, |workspace, _, cx| workspace.open_paths(paths, cx))
        .unwrap();
    let block = |cx: &TestAppContext| {
        window
            .read_with(cx, |workspace, _| workspace.players().first().cloned())
            .unwrap()
    };
    let ready = testing::wait_until(cx, |cx| block(cx).is_some());
    assert!(ready, "{} opens", first.display());
    let block = block(cx).unwrap();
    known(&block, cx);
    let playlist = [first, then].map(|file| Source::File(file.to_owned()));
    block.update(cx, |view, cx| {
        view.pause();
        view.set_playlist(playlist.into(), cx);
        view.seek(0.0);
        cx.notify();
    });
    block
}

/// Wait till `block`'s file has opened, and how long it is is known.
fn known(block: &Entity<PlayerView>, cx: &mut VisualTestContext) {
    let known = testing::wait_until(cx, |cx| {
        block.read_with(cx, |view, _| {
            view.player().is_known() && view.duration().is_some()
        })
    });
    assert!(known, "its file opens");
}

/// `block`, paused, `left` seconds before its end, as it shows there.
fn before_the_end(block: &Entity<PlayerView>, left: f64, cx: &mut VisualTestContext) {
    known(block, cx);
    let time = block.update(cx, |view, cx| {
        let time = view.duration().expect("its length") - left;
        view.pause();
        view.seek(time);
        cx.notify();
        time
    });
    let there = testing::wait_until(cx, |cx| {
        block.read_with(cx, |view, _| (view.position() - time).abs() < 0.05)
    });
    assert!(there, "{left} s before its end");
}

/// Play `block` from just before its end, ticking it as its window does,
/// till it has played out, and on a while: whether it played out.
fn play_out(block: &Entity<PlayerView>, cx: &mut VisualTestContext) -> bool {
    block.update(cx, |view, cx| {
        let duration = view.duration().expect("its length");
        view.seek_to(duration - 0.2, cx);
        view.play();
    });
    let ended = testing::wait_until(cx, |cx| {
        block.update(cx, |view, cx| view.background_tick(cx));
        block.read_with(cx, |view, _| view.player().has_played_out())
    });
    for _ in 0..10 {
        block.update(cx, |view, cx| view.background_tick(cx));
        cx.run_until_parked();
    }
    ended
}

/// Whether `block` comes to play `path`.
fn comes_to(block: &Entity<PlayerView>, path: &Path, cx: &mut VisualTestContext) -> bool {
    testing::wait_until(cx, |cx| {
        block.read_with(cx, |view, _| view.file() == Some(path))
    })
}

fn file(block: &Entity<PlayerView>, cx: &VisualTestContext) -> PathBuf {
    block.read_with(cx, |view, _| view.file().expect("a file").to_owned())
}

/// The note `block` shows, if any.
fn noted(block: &Entity<PlayerView>, cx: &VisualTestContext) -> Option<String> {
    block.read_with(cx, |view, _| match &view.osd {
        Some((Osd::Text(text), _)) => Some(text.to_string()),
        _ => None,
    })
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

#[test]
fn a_video_over_a_minute_counts_down_its_last_15_seconds() {
    assert_eq!(up_next(30., 100., false), None, "not yet");
    assert_eq!(up_next(84.9, 100., false), None);
    assert_eq!(up_next(85., 100., false), Some(UpNext::Counting(15.)));
    assert_eq!(up_next(99.5, 100., false), Some(UpNext::Counting(0.5)));
    assert_eq!(up_next(100., 100., false), None, "over at its end");
    assert_eq!(up_next(50., 60., false), None, "a minute long, no more");
    assert_eq!(
        up_next(50.5, 60.5, false),
        Some(UpNext::Counting(10.)),
        "a little over"
    );
    // Called off, the button shows in its place, and through the end.
    assert_eq!(up_next(85., 100., true), Some(UpNext::CalledOff));
    assert_eq!(up_next(100., 100., true), Some(UpNext::CalledOff));
    assert_eq!(up_next(84.9, 100., true), None);
    assert_eq!(up_next(55., 60., true), None);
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
    assert!(arc(Bounds::default(), 0.).is_none(), "nothing to draw");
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
    assert!(!testing::shows(&mut cx, "up-next-note"), "not yet");

    // A quarter of the way through it: 3.75 s left, 4 shown.
    before_the_end(&block, COUNTDOWN / 4., &mut cx);
    assert!(matches!(
        block.read_with(&cx, |view, cx| view.up_next_now(cx)),
        Some(UpNext::Counting(_))
    ));
    let countdown = testing::find(&mut cx, "up-next-countdown");
    let note = testing::find(&mut cx, "up-next-note");
    assert!(note.contains(&countdown.center()), "on its note");
    assert!(
        countdown.right() + px(8.) <= testing::find(&mut cx, "up-next").left(),
        "before its button, as far apart as buttons are"
    );
    let (text, paths) = drawn_in(countdown, &mut cx);
    assert_eq!(text, ["4"]);
    assert!(!testing::shows(&mut cx, "up-next-stay"));
    // All the way round, faint, and a quarter of the way clockwise from
    // its top, bright: the top right of the ring.
    let [(round, faint), (quarter, bright)] = <[_; 2]>::try_from(paths).unwrap();
    assert_eq!(
        (faint, bright),
        (overlay::track().into(), overlay::text().into())
    );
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
    testing::hover(&mut cx, "up-next-countdown");
    assert!(testing::shows(&mut cx, "up-next-stay"));
    assert!(drawn_in(countdown, &mut cx).0.is_empty());
    // Clicked, it calls going on off: the button stays, to the end.
    testing::click(&mut cx, "up-next-countdown");
    assert!(block.read_with(&cx, |view, _| view.stays()));
    assert!(!testing::shows(&mut cx, "up-next-countdown"));
    assert!(play_out(&block, &mut cx), "it plays out");
    assert_eq!(file(&block, &cx), long, "and stays");
    assert!(testing::shows(&mut cx, "up-next"));

    // The button plays the next by hand, which counts down again.
    testing::click(&mut cx, "up-next");
    assert!(comes_to(&block, &next, &mut cx), "the next file plays");
    assert!(!block.read_with(&cx, |view, _| view.stays()));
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
    testing::click(&mut cx, "up-next");
    assert!(comes_to(&block, &next, &mut cx));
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
    assert!(!testing::shows(&mut cx, "up-next-note"));

    // Still in them, counting down: the countdown in its place, and
    // skipping plays the next file, not the scene after them.
    before_the_end(&block, 10., &mut cx);
    assert!(testing::shows(&mut cx, "up-next-countdown"));
    assert!(!testing::shows(&mut cx, "skip"));
    assert_eq!(skip_now(&cx), Some(Skip::NextEpisode));
    block.update(&mut cx, |view, cx| view.skip(cx));
    assert!(comes_to(&block, &next, &mut cx), "the next file plays");
}

#[gpui::test]
fn a_video_with_nothing_next_counts_nothing_down(cx: &mut TestAppContext) {
    let Some(long) = testing::long_video() else {
        return;
    };
    let (window, mut cx) = testing::start(cx);
    let block = opened_before(window, &fixture("clip.mp4"), &long, &mut cx);
    block.update(&mut cx, |view, cx| view.open_next_episode(cx));
    assert!(comes_to(&block, &long, &mut cx));
    before_the_end(&block, 5., &mut cx);
    assert_eq!(
        block.read_with(&cx, |view, cx| view.up_next_now(cx)),
        None,
        "last in its playlist"
    );
    assert!(!testing::shows(&mut cx, "up-next-note"));
}

#[gpui::test]
fn a_sound_file_counts_nothing_down(cx: &mut TestAppContext) {
    let (Some(sound), Some(long)) = (long_sound(), testing::long_video()) else {
        return;
    };
    let (window, mut cx) = testing::start(cx);
    let block = opened_before(window, &sound, &long, &mut cx);
    before_the_end(&block, 5., &mut cx);
    assert!(block.read_with(&cx, |view, cx| view.goes_on(cx)));
    assert_eq!(block.read_with(&cx, |view, cx| view.up_next_now(cx)), None);
}

#[gpui::test]
fn a_file_stays_at_its_end_once_going_on_is_called_off(cx: &mut TestAppContext) {
    let (first, next) = (fixture("clip.mp4"), fixture("clip-ip.mkv"));
    let (window, mut cx) = testing::start(cx);
    let block = opened_before(window, &first, &next, &mut cx);
    before_the_end(&block, 0.5, &mut cx);
    assert_eq!(
        block.read_with(&cx, |view, cx| view.up_next_now(cx)),
        None,
        "too short to count down"
    );

    let id = block.read_with(&cx, |view, _| view.id().to_string());
    let stay = Invocation::new("block.playback.stay").on_block(&id);
    let target = Target {
        window: None,
        block: Some(id.clone()),
    };
    let stays = |cx: &mut VisualTestContext| {
        TestAppContext::update(cx, |cx| api::state("block.playback.stay", &target, cx))
    };
    assert_eq!(stays(&mut cx), Ok(json!(false)));
    TestAppContext::update(&cx, |cx| api::run(stay.clone(), cx)).unwrap();
    cx.run_until_parked();
    assert_eq!(stays(&mut cx), Ok(json!(true)));
    assert!(play_out(&block, &mut cx), "it plays out");
    assert_eq!(file(&block, &cx), first, "and stays");

    // The next goes on again, as files do; the last has nothing to.
    block.update(&mut cx, |view, cx| view.open_next_episode(cx));
    assert!(comes_to(&block, &next, &mut cx));
    assert_eq!(stays(&mut cx), Ok(json!(false)));
    block.update(&mut cx, |view, cx| view.stay(cx));
    assert_eq!(noted(&block, &cx).as_deref(), Some("Nothing plays next"));
    assert_eq!(stays(&mut cx), Ok(json!(false)));
}

#[gpui::test]
fn a_file_without_a_playlist_goes_on_to_its_next_episode_as_settings_say(cx: &mut TestAppContext) {
    let (first, _) = testing::episodes();
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |workspace, _, cx| {
            workspace.open_paths(vec![first], cx)
        })
        .unwrap();
    let block = |cx: &TestAppContext| {
        window
            .read_with(cx, |workspace, _| workspace.players().first().cloned())
            .unwrap()
    };
    assert!(testing::wait_until(&mut cx, |cx| block(cx).is_some()));
    let block = block(&cx).unwrap();
    let known = testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| view.folder_files().is_some())
    });
    assert!(known, "its folder is looked through");
    assert!(block.read_with(&cx, |view, cx| view.goes_on(cx)));
    cx.update(|_, cx| Settings::update(cx, false, |s| s.play_next_episode = false));
    assert!(
        !block.read_with(&cx, |view, cx| view.goes_on(cx)),
        "turned off"
    );
    cx.update(|_, cx| {
        Settings::update(cx, false, |s| {
            s.play_next_episode = Settings::default().play_next_episode;
        });
    });
}
