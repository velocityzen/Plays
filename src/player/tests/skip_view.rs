use std::fs;
use std::path::{Path, PathBuf};

use gpui::{Background, Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::*;
use crate::api::{self, Invocation, Target};
use crate::media::Source;
use crate::media::chapters::{Chapter, Part};
use crate::media::tests::made::{kept, made_in};
use crate::player::osd::Osd;
use crate::player::playlist::Playlist;
use crate::player::skip::{After, COUNTDOWN};
use crate::player_window::PlayerWindowHandle;
use crate::settings::Settings;
use crate::ui::testing::{self, fixture};

/// `from`, copied as `name` in the media made for the tests, and again
/// once it's made another way.
fn copied(name: &str, from: &Path) -> PathBuf {
    let how = fs::read_to_string(from.with_added_extension("made")).unwrap_or_default();
    let recipe = format!("a copy of {}, made by {how}", from.display());
    made_in(&kept(), name, &recipe, |into| {
        fs::copy(from, into)
            .map(drop)
            .map_err(|err| err.to_string())
    })
}

/// A folder of episodes `1.mkv`, `10.mkv` and `2.mkv`, the first an
/// `episode`, so that by name `10.mkv` comes after it, and by number
/// `2.mkv`: the first and the others.
fn numbered() -> (PathBuf, PathBuf, PathBuf) {
    let (first, second) = testing::episodes();
    (
        copied("numbered/1.mkv", &first),
        copied("numbered/10.mkv", &second),
        copied("numbered/2.mkv", &second),
    )
}

/// Whether `block` comes to play `path`.
fn comes_to(block: &Entity<Block>, path: &Path, cx: &mut VisualTestContext) -> bool {
    testing::wait_until(cx, |cx| {
        block.read_with(cx, |view, _| view.file() == Some(path))
    })
}

/// The block `window` opens `path` in, paused, once it's open and its
/// folder looked through.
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
                player_window.players().first().cloned()
            })
            .unwrap()
    };
    let ready = testing::wait_until(cx, |cx| {
        block(cx).is_some_and(|block| {
            block.read_with(cx, |view, _| {
                view.player().is_known() && view.folder_files().is_some()
            })
        })
    });
    assert!(ready, "{} opens", path.display());
    let block = block(cx).unwrap();
    block.update(cx, |view, cx| {
        view.pause();
        view.seek(0.0);
        cx.notify();
    });
    block
}

/// What skipping `block` does once it's at `time`.
fn skip_at(block: &Entity<Block>, time: f64, cx: &mut VisualTestContext) -> Option<Skip> {
    block.update(cx, |view, cx| {
        view.seek(time);
        cx.notify();
    });
    let there = testing::wait_until(cx, |cx| {
        block.read_with(cx, |view, _| (view.position() - time).abs() < 0.05)
    });
    assert!(
        there,
        "at {}",
        block.read_with(cx, |view, _| view.position())
    );
    block.read_with(cx, |view, cx| view.skip_now(cx))
}

/// What `block.inspect` says of `block`, as a script or `plays` reads it.
fn inspected(block: &Entity<Block>, cx: &VisualTestContext) -> Value {
    let id = block.read_with(cx, |view, _| view.id().to_string());
    let inspect = Invocation::new("block.inspect").on_block(&id);
    TestAppContext::update(cx, |cx| api::run(inspect, cx)).unwrap()
}

/// The note `block` shows, if any.
fn noted(block: &Entity<Block>, cx: &VisualTestContext) -> Option<String> {
    block.read_with(cx, |view, _| match &view.osd {
        Some((Osd::Text(text), _)) => Some(text.to_string()),
        _ => None,
    })
}

#[gpui::test]
fn skips_the_intro_and_past_the_credits_to_the_next_episode(cx: &mut TestAppContext) {
    let (first, second) = testing::episodes();
    let (window, mut cx) = testing::start(cx);
    let block = opened(window, &first, &mut cx);

    assert_eq!(
        skip_at(&block, 0.0, &mut cx),
        Some(Skip::Past(Part::Intro, 1.0))
    );
    assert_eq!(
        inspected(&block, &cx)["skip"],
        json!({"label": "Skip Intro", "to": 1.0}),
        "as block.inspect says"
    );
    // A note's button, as round as the note it's on and as far in all
    // round.
    let (note, button) = (
        testing::find(&mut cx, "skip-note"),
        testing::find(&mut cx, "skip"),
    );
    let inset = panel::NOTE_PADDING_Y;
    assert_eq!(button.origin, note.origin + point(inset, inset));
    assert_eq!(button.size.width, note.size.width - inset * 2.);
    assert_eq!(button.size.height, note.size.height - inset * 2.);
    // A press on it doesn't drag the window by the picture under it.
    testing::drag_by(&mut cx, "skip", point(px(-40.), px(-30.)));
    let view = testing::view_of(window, &block, &cx);
    assert_eq!(view.read_with(&cx, |view, _| view.window_moves), 0);
    skip_at(&block, 0.0, &mut cx);
    testing::click(&mut cx, "skip");
    let past = testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| (view.position() - 1.0).abs() < 0.05)
    });
    assert!(past, "past the intro");
    assert!(
        !testing::shows(&mut cx, "skip"),
        "its story: nothing to skip"
    );
    block.update(&mut cx, |view, cx| view.skip(cx));
    assert_eq!(noted(&block, &cx).as_deref(), Some("Nothing to skip"));

    // Credits it ends with: the next episode in its folder.
    assert_eq!(
        skip_at(&block, 2.2, &mut cx),
        Some(Skip::Next { countdown: None })
    );
    testing::click(&mut cx, "skip");
    assert!(comes_to(&block, &second, &mut cx), "the next episode plays");
}

#[gpui::test]
fn skipping_plays_the_next_file_while_next_episode_shows(cx: &mut TestAppContext) {
    let Some(long) = testing::long_video() else {
        return;
    };
    let next = testing::fixture("clip.mp4");
    let (window, mut cx) = testing::start(cx);
    let block = opened(window, &long, &mut cx);
    let playlist = Playlist::new(vec![Source::File(long.clone()), Source::File(next.clone())]);
    block.update(&mut cx, |view, _| view.playlist = playlist);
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
    assert!(comes_to(&block, &next, &mut cx), "the next file plays");
}

#[gpui::test]
fn the_next_episode_is_the_one_numbered_one_more_not_the_next_by_name(cx: &mut TestAppContext) {
    let (first, _, two) = numbered();
    let (window, mut cx) = testing::start(cx);
    let block = opened(window, &first, &mut cx);
    assert_eq!(
        skip_at(&block, 2.2, &mut cx),
        Some(Skip::Next { countdown: None })
    );
    testing::click(&mut cx, "skip");
    assert!(comes_to(&block, &two, &mut cx), "2.mkv plays, not 10.mkv");
}

#[gpui::test]
fn in_a_playlist_the_next_episode_is_its_next_file(cx: &mut TestAppContext) {
    let (first, ten, _) = numbered();
    let (window, mut cx) = testing::start(cx);
    let block = opened(window, &first, &mut cx);
    let playlist = |files: [&PathBuf; 2]| {
        let mut playlist =
            Playlist::new(files.map(|file| Source::File(file.clone())).into()).unwrap();
        playlist.go_to(&Source::File(first.clone()));
        Some(playlist)
    };

    // Last in it: none, though its folder has one numbered one more.
    block.update(&mut cx, |view, _| view.playlist = playlist([&ten, &first]));
    assert_eq!(skip_at(&block, 2.2, &mut cx), None);

    block.update(&mut cx, |view, _| view.playlist = playlist([&first, &ten]));
    assert_eq!(
        skip_at(&block, 2.2, &mut cx),
        Some(Skip::Next { countdown: None })
    );
    testing::click(&mut cx, "skip");
    assert!(comes_to(&block, &ten, &mut cx), "its next, numbered or not");
}

#[gpui::test]
fn credits_are_left_to_play_where_none_is_numbered_one_more(cx: &mut TestAppContext) {
    let (first, second) = testing::episodes();
    let first = copied("unnumbered/1.mkv", &first);
    copied("unnumbered/3.mkv", &second);
    let (window, mut cx) = testing::start(cx);
    let block = opened(window, &first, &mut cx);
    assert!(
        block.read_with(&cx, |view, _| view.has_beside(1)),
        "3.mkv is next by name"
    );
    assert_eq!(skip_at(&block, 2.2, &mut cx), None);
    assert!(!testing::shows(&mut cx, "skip"));
}

#[gpui::test]
fn credits_a_last_episode_ends_with_are_left_to_play(cx: &mut TestAppContext) {
    let last = testing::episode("last-episode");
    let (window, mut cx) = testing::start(cx);
    let block = opened(window, &last, &mut cx);
    assert_eq!(skip_at(&block, 2.2, &mut cx), None);
    assert!(!testing::shows(&mut cx, "skip"));
}

/// A sound file over a minute long, where it's been put in `ignore/`.
fn long_sound() -> Option<PathBuf> {
    testing::ignored("01 Рэп больше не кал.m4a")
}

/// The block `window` opens `first` in, paused at its start, `then` after
/// it in its playlist.
fn opened_before(
    window: PlayerWindowHandle,
    first: &Path,
    then: &Path,
    cx: &mut VisualTestContext,
) -> Entity<Block> {
    let paths = vec![first.to_owned()];
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    let block = |cx: &TestAppContext| {
        window
            .read_with(cx, |player_window, _| {
                player_window.players().first().cloned()
            })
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
fn known(block: &Entity<Block>, cx: &mut VisualTestContext) {
    let known = testing::wait_until(cx, |cx| {
        block.read_with(cx, |view, _| {
            view.player().is_known() && view.duration().is_some()
        })
    });
    assert!(known, "its file opens");
}

/// `block`, paused, `left` seconds before its end, as it shows there.
fn before_the_end(block: &Entity<Block>, left: f64, cx: &mut VisualTestContext) {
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
fn play_out(block: &Entity<Block>, cx: &mut VisualTestContext) -> bool {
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

fn file(block: &Entity<Block>, cx: &VisualTestContext) -> PathBuf {
    block.read_with(cx, |view, _| view.file().expect("a file").to_owned())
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
    testing::hover(&mut cx, "skip-countdown");
    assert!(testing::shows(&mut cx, "skip-stay"));
    assert!(drawn_in(countdown, &mut cx).0.is_empty());
    // Clicked, it calls going on off: the button stays, to the end.
    testing::click(&mut cx, "skip-countdown");
    assert!(block.read_with(&cx, |view, _| view.stays()));
    assert!(!testing::shows(&mut cx, "skip-countdown"));
    assert!(play_out(&block, &mut cx), "it plays out");
    assert_eq!(file(&block, &cx), long, "and stays");
    assert!(testing::shows(&mut cx, "skip"));

    // The button plays the next by hand, which counts down again.
    testing::click(&mut cx, "skip");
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
    testing::click(&mut cx, "skip");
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

#[gpui::test]
fn a_file_stays_at_its_end_once_going_on_is_called_off(cx: &mut TestAppContext) {
    let (first, next) = (fixture("clip.mp4"), fixture("clip-ip.mkv"));
    let (window, mut cx) = testing::start(cx);
    let block = opened_before(window, &first, &next, &mut cx);
    before_the_end(&block, 0.5, &mut cx);
    assert_eq!(
        block.read_with(&cx, |view, cx| view.skip_now(cx)),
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
    assert_eq!(inspected(&block, &cx)["stays"], json!(true));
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
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![first], cx)
        })
        .unwrap();
    let block = |cx: &TestAppContext| {
        window
            .read_with(cx, |player_window, _| {
                player_window.players().first().cloned()
            })
            .unwrap()
    };
    assert!(testing::wait_until(&mut cx, |cx| block(cx).is_some()));
    let block = block(&cx).unwrap();
    let known = testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| view.folder_files().is_some())
    });
    assert!(known, "its folder is looked through");
    assert_eq!(
        block.read_with(&cx, |view, cx| view.skip_state(cx).after),
        After::GoesOn
    );
    cx.update(|_, cx| Settings::update(cx, false, |s| s.play_next_episode = false));
    assert_eq!(
        block.read_with(&cx, |view, cx| view.skip_state(cx).after),
        After::ByHand,
        "turned off"
    );
    cx.update(|_, cx| {
        Settings::update(cx, false, |s| {
            s.play_next_episode = Settings::default().play_next_episode;
        });
    });
}

#[test]
fn no_ring_is_drawn_none_of_the_way_round() {
    assert!(arc(Bounds::default(), 0.).is_none());
}
