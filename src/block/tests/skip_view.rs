use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{Background, Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::*;
use crate::api::{self, Invocation, Target};
use crate::block::playlist::Playlist;
use crate::block::skip::After;
use crate::player_window::PlayerWindowHandle;
use crate::settings::{PanelLook, Save, Settings};
use crate::testing::{self, fixture};
use crate::time::Seconds;
use media::Source;
use media::chapters::Part;
use media::testing::made::{made_in, media_folder};

/// `from`, copied as `name` in the media made for the tests, and again
/// once it's made another way.
fn copied(name: &str, from: &Path) -> PathBuf {
    let how = fs::read_to_string(from.with_added_extension("made")).unwrap_or_default();
    let recipe = format!("a copy of {}, made by {how}", from.display());
    made_in(&media_folder(), name, &recipe, |into| {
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

/// Wait till `block` comes to play `path`.
pub(super) fn comes_to(block: &Entity<Block>, path: &Path, cx: &mut VisualTestContext) {
    testing::wait_until(cx, |cx| {
        block.read_with(cx, |view, _| view.file() == Some(path))
    });
}

/// The block `window` opens `path` in, paused, once it's open and its
/// folder looked through.
pub(super) fn opened(
    window: PlayerWindowHandle,
    path: &Path,
    cx: &mut VisualTestContext,
) -> Entity<Block> {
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
                view.player().is_known() && view.folder_files().is_some()
            })
        })
    });
    let block = block(cx).unwrap();
    block.update(cx, |view, cx| {
        view.pause();
        view.seek(Seconds(0.0));
        cx.notify();
    });
    block
}

/// What skipping `block` does once it's at `time`.
pub(super) fn skip_at(
    block: &Entity<Block>,
    time: f64,
    cx: &mut VisualTestContext,
) -> Option<Skip> {
    block.update(cx, |view, cx| {
        view.seek(Seconds(time));
        cx.notify();
    });
    testing::wait_until(cx, |cx| {
        block.read_with(cx, |view, _| (view.position() - time).abs() < 0.05)
    });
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
    block.read_with(cx, |view, _| view.noted())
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
    let inset = panel::BORDER + panel::NOTE_PADDING_Y;
    assert_eq!(button.origin, note.origin + point(inset, inset));
    assert_eq!(button.size.width, note.size.width - inset * 2.);
    assert_eq!(button.size.height, note.size.height - inset * 2.);
    // A press on it doesn't drag the window by the picture under it.
    testing::drag_by(&mut cx, "skip", point(px(-40.), px(-30.)));
    let view = testing::view_of(window, &block, &cx);
    assert_eq!(view.read_with(&cx, |view, _| view.hooks.window_moves), 0);
    // Showing video only, it fades out, and then isn't there to press.
    let video_only = |on, cx: &mut VisualTestContext| {
        window
            .update(cx, |player_window, window, cx| {
                player_window.set_video_only(on, window, cx)
            })
            .unwrap();
        cx.run_until_parked();
    };
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.panels = PanelLook::Glass));
    testing::fade_over(&mut cx, testing::SLOWLY);
    let shown = testing::find(&mut cx, "skip-note");
    video_only(true, &mut cx);
    assert_eq!(
        testing::find(&mut cx, "skip-note"),
        shown,
        "above the controls as they fade out too"
    );
    cx.executor().advance_clock(testing::A_MOMENT);
    let going = testing::opacity_at(&mut cx, shown.center());
    assert!(going < 1. && going > 0.9, "{going}: fading out");
    testing::fade_over(&mut cx, Duration::ZERO);
    video_only(false, &mut cx);
    video_only(true, &mut cx);
    assert!(!testing::shows(&mut cx, "skip"), "showing video only");
    video_only(false, &mut cx);
    skip_at(&block, 0.0, &mut cx);
    // It runs the command, as a key or a script does.
    cx.update(|_, cx| api::hooks::record(cx));
    let id = block.read_with(&cx, |view, _| view.id().to_string());
    let skip = Invocation::new("block.playback.skip").on_block(&id);
    testing::click(&mut cx, "skip");
    testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| (view.position() - 1.0).abs() < 0.05)
    });
    assert_eq!(
        cx.update(|_, cx| api::hooks::recorded(cx)),
        std::slice::from_ref(&skip)
    );
    assert!(
        !testing::shows(&mut cx, "skip"),
        "its story: nothing to skip"
    );
    TestAppContext::update(&cx, |cx| api::run(skip.clone(), cx)).unwrap();
    assert_eq!(noted(&block, &cx).as_deref(), Some("Nothing to skip"));
    cx.update(|_, cx| api::hooks::recorded(cx));

    // Credits it ends with: the next episode in its folder.
    assert_eq!(
        skip_at(&block, 2.2, &mut cx),
        Some(Skip::Next { countdown: None })
    );
    testing::click(&mut cx, "skip");
    comes_to(&block, &second, &mut cx);
    assert_eq!(
        cx.update(|_, cx| api::hooks::recorded(cx)).first(),
        Some(&skip)
    );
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
    comes_to(&block, &two, &mut cx);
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
    block.update(&mut cx, |view, _| {
        view.set_playlist_as(playlist([&ten, &first]))
    });
    assert_eq!(skip_at(&block, 2.2, &mut cx), None);

    block.update(&mut cx, |view, _| {
        view.set_playlist_as(playlist([&first, &ten]))
    });
    assert_eq!(
        skip_at(&block, 2.2, &mut cx),
        Some(Skip::Next { countdown: None })
    );
    testing::click(&mut cx, "skip");
    comes_to(&block, &ten, &mut cx);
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

/// The block `window` opens `first` in, paused at its start, `then` after
/// it in its playlist.
pub(super) fn opened_before(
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
                player_window.all_blocks().first().cloned()
            })
            .unwrap()
    };
    testing::wait_until(cx, |cx| block(cx).is_some());
    let block = block(cx).unwrap();
    known(&block, cx);
    let playlist = [first, then].map(|file| Source::File(file.to_owned()));
    block.update(cx, |view, cx| {
        view.pause();
        view.set_playlist(playlist.into(), cx);
        view.seek(Seconds(0.0));
        cx.notify();
    });
    block
}

/// Wait till `block`'s file has opened, and how long it is is known.
fn known(block: &Entity<Block>, cx: &mut VisualTestContext) {
    testing::wait_until(cx, |cx| {
        block.read_with(cx, |view, _| {
            view.player().is_known() && view.duration().is_some()
        })
    });
}

/// `block`, paused, `left` seconds before its end, as it shows there.
pub(super) fn before_the_end(block: &Entity<Block>, left: f64, cx: &mut VisualTestContext) {
    known(block, cx);
    let time = block.update(cx, |view, cx| {
        let time = view.duration().expect("its length") - left;
        view.pause();
        view.seek(Seconds(time));
        cx.notify();
        time
    });
    testing::wait_until(cx, |cx| {
        block.read_with(cx, |view, _| (view.position() - time).abs() < 0.05)
    });
}

/// Play `block` from just before its end, ticking it as its window does,
/// the app's clock a tenth of a second on each time once it has what's
/// due, till it has played out, and on a while: whether it played out
/// within 10 seconds of it.
pub(super) fn play_out(block: &Entity<Block>, cx: &mut VisualTestContext) -> bool {
    block.update(cx, |view, cx| {
        let duration = view.duration().expect("its length");
        view.seek_to(Seconds(duration - 0.2), cx);
        view.play();
    });
    let ended = (0..100).any(|_| {
        testing::step_clock(cx, Duration::from_millis(100));
        block.update(cx, |view, cx| view.background_tick(cx));
        block.read_with(cx, |view, _| view.player().has_played_out())
    });
    for _ in 0..10 {
        block.update(cx, |view, cx| view.background_tick(cx));
        cx.run_until_parked();
    }
    ended
}

pub(super) fn file(block: &Entity<Block>, cx: &VisualTestContext) -> PathBuf {
    block.read_with(cx, |view, _| view.file().expect("a file").to_owned())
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
    comes_to(&block, &next, &mut cx);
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
                player_window.all_blocks().first().cloned()
            })
            .unwrap()
    };
    testing::wait_until(&mut cx, |cx| block(cx).is_some());
    let block = block(&cx).unwrap();
    // A video's: once it's known to be one.
    testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| {
            view.player().is_known() && view.folder_files().is_some()
        })
    });
    assert_eq!(
        block.read_with(&cx, |view, cx| view.skip_state(cx).after),
        After::GoesOn
    );
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.play_next_episode = false));
    assert_eq!(
        block.read_with(&cx, |view, cx| view.skip_state(cx).after),
        After::ByHand,
        "turned off"
    );
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.play_next_episode = Settings::default().play_next_episode;
        });
    });
}

#[test]
fn no_ring_is_drawn_none_of_the_way_round() {
    assert!(arc(Bounds::default(), 0.).is_none());
}

#[gpui::test]
fn a_clip_shows_how_far_it_is_until_its_cross_stops_it(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let block = opened(window, &fixture("clip.mp4"), &mut cx);
    block.update(&mut cx, |view, cx| view.begin_clip_at(0.25, cx));
    cx.run_until_parked();
    assert_eq!(inspected(&block, &cx)["saving_clip"], json!(0.25));
    assert!(!testing::shows(&mut cx, "stop-clip"), "it may be quick");

    testing::step_clock(&mut cx, Duration::from_millis(400));
    block.update(&mut cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let ring = testing::find(&mut cx, "stop-clip");
    assert!(testing::find(&mut cx, "clip-note").contains(&ring.center()));
    let (text, paths) = drawn_in(testing::find(&mut cx, "clip-note"), &mut cx);
    assert_eq!(text, ["Saving clip 25%"]);
    // A quarter of the way round, from its top to its right.
    let (quarter, _) = paths[1];
    let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.5);
    assert!(near(quarter.top(), ring.top()) && near(quarter.right(), ring.right()));
    assert!(quarter.left() > ring.center().x - px(0.5));

    cx.update(|_, cx| crate::api::hooks::record(cx));
    testing::click(&mut cx, "stop-clip");
    let id = block.read_with(&cx, |view, _| view.id().to_string());
    assert_eq!(
        cx.update(|_, cx| crate::api::hooks::recorded(cx)),
        [Invocation::new("block.playback.stop_clip").on_block(&id)]
    );
    assert!(!testing::shows(&mut cx, "clip-note"));
    assert_eq!(inspected(&block, &cx)["saving_clip"], Value::Null);
    assert_eq!(noted(&block, &cx).unwrap(), "Stopped saving the clip");
}

/// The panel is as wide at each percent as at 100%, and has room for it. The
/// percent sign moves only as a digit is added.
#[test]
fn the_panel_of_a_clip_keeps_its_size() {
    let cx = &mut TestAppContext::with_native_text();
    let (window, mut cx) = testing::start(cx);
    let block = opened(window, &fixture("clip.mp4"), &mut cx);
    let mut panel_at = |percent: u32| {
        block.update(&mut cx, |view, cx| {
            // Halfway into the percent, as it's rounded down.
            view.begin_clip_at((f64::from(percent) + 0.5) / 100., cx);
        });
        testing::step_clock(&mut cx, Duration::from_millis(400));
        block.update(&mut cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let panel = testing::find(&mut cx, "clip-note");
        let mut painted = testing::painted(&mut cx).into_iter();
        let text = format!("Saving clip {percent}%");
        let (_, over) = painted.find(|(drawn, _)| *drawn == text).unwrap();
        assert!(
            over.right() <= panel.right(),
            "{text}: {over:?} in {panel:?}"
        );
        (panel, over.right())
    };
    let (last, _) = panel_at(100);
    for alike in [&[0, 1, 9][..], &[10, 11, 47, 74, 99]] {
        let (_, sign) = panel_at(alike[0]);
        for &percent in alike {
            assert_eq!(panel_at(percent), (last, sign), "{percent}%");
        }
    }
}

/// Over Skip's button, with room for both.
#[gpui::test]
fn a_clip_shows_above_the_skip_button(cx: &mut TestAppContext) {
    let (first, _) = testing::episodes();
    let (window, mut cx) = testing::start(cx);
    let block = opened(window, &first, &mut cx);
    assert!(skip_at(&block, 2.2, &mut cx).is_some());
    let alone = testing::find(&mut cx, "skip-note");
    block.update(&mut cx, |view, cx| view.begin_clip_at(0.5, cx));
    testing::step_clock(&mut cx, Duration::from_millis(400));
    block.update(&mut cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let (clip, skip) = (
        testing::find(&mut cx, "clip-note"),
        testing::find(&mut cx, "skip-note"),
    );
    assert_eq!(skip, alone, "where it was");
    assert!(clip.bottom() < skip.top());
    assert_eq!(clip.right(), skip.right());
}

/// What's drawn within `area`: the text, and the paths, with their colors.
pub(super) fn drawn_in(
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
