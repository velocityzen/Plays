use std::fs;
use std::path::{Path, PathBuf};

use gpui::{Entity, TestAppContext, VisualTestContext, WindowHandle, point, px};

use super::*;
use crate::media::Source;
use crate::media::tests::made::{kept, made_in};
use crate::ui::player::osd::Osd;
use crate::ui::player::playlist::Playlist;
use crate::ui::testing;
use crate::ui::workspace::Workspace;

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
fn comes_to(block: &Entity<PlayerView>, path: &Path, cx: &mut VisualTestContext) -> bool {
    testing::wait_until(cx, |cx| {
        block.read_with(cx, |view, _| view.file() == Some(path))
    })
}

/// The block `window` opens `path` in, paused, once it's open and its
/// folder looked through.
fn opened(
    window: WindowHandle<Workspace>,
    path: &Path,
    cx: &mut VisualTestContext,
) -> Entity<PlayerView> {
    let paths = vec![path.to_owned()];
    window
        .update(cx, |workspace, _, cx| workspace.open_paths(paths, cx))
        .unwrap();
    let block = |cx: &TestAppContext| {
        window
            .read_with(cx, |workspace, _| workspace.players().first().cloned())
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
fn skip_at(block: &Entity<PlayerView>, time: f64, cx: &mut VisualTestContext) -> Option<Skip> {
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

/// The note `block` shows, if any.
fn noted(block: &Entity<PlayerView>, cx: &VisualTestContext) -> Option<String> {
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
    assert_eq!(Skip::Past(Part::Intro, 1.0).label(), "Skip Intro");
    assert_eq!(Skip::Past(Part::Credits, 6.0).label(), "Skip Credits");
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
    assert_eq!(block.read_with(&cx, |view, _| view.window_moves), 0);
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
    assert_eq!(skip_at(&block, 2.2, &mut cx), Some(Skip::NextEpisode));
    assert_eq!(Skip::NextEpisode.label(), "Next Episode");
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
    assert_eq!(
        skip_at(&block, duration - 10., &mut cx),
        Some(Skip::NextEpisode),
        "as its countdown to it shows"
    );
    block.update(&mut cx, |view, cx| view.stay(cx));
    assert_eq!(
        skip_at(&block, duration - 10., &mut cx),
        Some(Skip::NextEpisode),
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
    assert_eq!(skip_at(&block, 2.2, &mut cx), Some(Skip::NextEpisode));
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
    assert_eq!(skip_at(&block, 2.2, &mut cx), Some(Skip::NextEpisode));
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
