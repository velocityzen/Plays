use std::fs;

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::*;
use crate::files::test_folder;
use crate::settings::{OverVideo, Save, Settings, SeveralFiles};
use crate::testing::{self, fixture};

/// A window's block playing `files` one after another, waiting, once its
/// first has opened.
fn playing(cx: &mut TestAppContext, files: &[&str]) -> (VisualTestContext, Entity<Block>) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |settings| {
            settings.autoplay = false;
            settings.several_files = SeveralFiles::Playlist;
        });
    });
    let paths = files.iter().map(|file| fixture(file)).collect();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    let block = super::super::tests::opened(window, &mut cx);
    (cx, block)
}

/// What `block`'s playlist window lists: each row's place, its file's
/// name, and whether it's the one it plays.
fn rows(block: &Entity<Block>, cx: &VisualTestContext) -> Vec<(usize, String, bool)> {
    block.read_with(cx, |block, _| {
        (block.playlist_rows().into_iter())
            .map(|row| (row.number, row.source.name(), row.current))
            .collect()
    })
}

fn row(number: usize, name: &str, current: bool) -> (usize, String, bool) {
    (number, name.to_owned(), current)
}

/// The file `block` plays, by its name.
fn plays(block: &Entity<Block>, cx: &VisualTestContext) -> String {
    block.read_with(cx, |block, _| block.player().source().name())
}

/// Play the one at `number` in `block`'s playlist, and wait till it's
/// opened: whether there was one there.
fn pick(block: &Entity<Block>, number: usize, cx: &mut VisualTestContext) -> bool {
    let picked = block.update(cx, |block, cx| block.play_in_playlist(number, cx));
    testing::wait_until(cx, |cx| {
        block.read_with(cx, |block, _| block.player().is_known())
    });
    picked
}

/// Add `files` to `block`'s playlist at `at`, and wait till they're in it.
fn add(block: &Entity<Block>, files: &[&str], at: Option<usize>, cx: &mut VisualTestContext) {
    let sources = files
        .iter()
        .map(|file| Source::File(fixture(file)))
        .collect();
    block.update(cx, |block, cx| {
        block.add_to_playlist(sources, at, cx).detach()
    });
    cx.run_until_parked();
}

#[gpui::test]
fn a_file_alone_is_listed_alone_and_files_added_to_it_make_a_playlist(cx: &mut TestAppContext) {
    let (mut cx, block) = playing(cx, &["clip.mp4"]);
    assert_eq!(rows(&block, &cx), [row(1, "clip.mp4", true)]);
    assert!(!block.read_with(&cx, |block, _| block.has_playlist()));

    add(&block, &["tone.m4a"], None, &mut cx);
    assert_eq!(
        rows(&block, &cx),
        [row(1, "clip.mp4", true), row(2, "tone.m4a", false)]
    );
    assert_eq!(
        block.read_with(&cx, |block, _| block.playlist_counter()),
        Some("1 of 2".into())
    );

    // A playlist file, as what it lists, at the start.
    let folder = test_folder("playlist-added");
    fs::create_dir_all(&folder).unwrap();
    let list = folder.join("two.m3u");
    let listed = format!(
        "{}\n{}\n",
        fixture("clip-subs.mkv").display(),
        fixture("tune.flac").display()
    );
    fs::write(&list, listed).unwrap();
    let sources = vec![Source::File(list)];
    block.update(&mut cx, |block, cx| {
        block.add_to_playlist(sources, Some(1), cx).detach()
    });
    cx.run_until_parked();
    assert_eq!(
        rows(&block, &cx),
        [
            row(1, "clip-subs.mkv", false),
            row(2, "tune.flac", false),
            row(3, "clip.mp4", true),
            row(4, "tone.m4a", false)
        ]
    );
}

#[gpui::test]
fn nothing_to_add_is_said_so_and_adds_nothing(cx: &mut TestAppContext) {
    let (mut cx, block) = playing(cx, &["clip.mp4"]);
    let empty = test_folder("playlist-nothing");
    fs::create_dir_all(&empty).unwrap();
    let sources = vec![Source::File(empty)];
    block.update(&mut cx, |block, cx| {
        block.add_to_playlist(sources, None, cx).detach()
    });
    cx.run_until_parked();
    assert_eq!(rows(&block, &cx), [row(1, "clip.mp4", true)]);
    assert_eq!(
        block.read_with(&cx, |block, _| block.noted()),
        Some("Nothing to add to its playlist".into())
    );
}

#[gpui::test]
fn plays_and_moves_files_in_it_and_no_others(cx: &mut TestAppContext) {
    let (mut cx, block) = playing(cx, &["clip.mp4", "clip-subs.mkv", "tone.m4a"]);
    let openings =
        |cx: &VisualTestContext| block.read_with(cx, |block, _| block.playback.openings());
    let playing = |cx: &VisualTestContext| block.read_with(cx, |block, _| block.is_playing());
    assert!(pick(&block, 2, &mut cx));
    assert_eq!(plays(&block, &cx), "clip-subs.mkv");
    assert!(!playing(&cx), "waiting, as the one before was");
    let opened = openings(&cx);
    assert!(pick(&block, 2, &mut cx), "the one it plays already");
    assert_eq!(plays(&block, &cx), "clip-subs.mkv");
    assert_eq!(openings(&cx), opened, "not opened again");
    // Playing, the one picked plays.
    block.update(&mut cx, |block, _| block.play());
    assert!(pick(&block, 1, &mut cx));
    testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| block.is_playing())
    });
    assert!(pick(&block, 2, &mut cx));

    // The one playing stays the one playing as it moves.
    assert!(block.update(&mut cx, |block, cx| block.move_in_playlist(&[2], 3, cx)));
    assert_eq!(
        rows(&block, &cx),
        [
            row(1, "clip.mp4", false),
            row(2, "tone.m4a", false),
            row(3, "clip-subs.mkv", true)
        ]
    );

    assert!(!pick(&block, 4, &mut cx), "past its last");
    assert!(!pick(&block, 0, &mut cx));
    assert!(!block.update(&mut cx, |block, cx| block.move_in_playlist(&[4], 1, cx)));
    assert!(!block.update(&mut cx, |block, cx| block.move_in_playlist(&[1], 0, cx)));
    assert!(!block.update(&mut cx, |block, cx| block.remove_from_playlist(&[4], cx)));
    assert_eq!(plays(&block, &cx), "clip-subs.mkv", "left as it was");
    assert_eq!(rows(&block, &cx).len(), 3);
}

#[gpui::test]
fn the_file_playing_taken_out_plays_on_unlisted_and_the_playlist_goes_on_from_its_first(
    cx: &mut TestAppContext,
) {
    let (mut cx, block) = playing(cx, &["clip.mp4", "clip-subs.mkv", "tone.m4a"]);
    pick(&block, 2, &mut cx);
    assert!(block.update(&mut cx, |block, cx| block.remove_from_playlist(&[2], cx)));
    assert_eq!(plays(&block, &cx), "clip-subs.mkv", "it plays on");
    assert_eq!(
        rows(&block, &cx),
        [row(1, "clip.mp4", false), row(2, "tone.m4a", false)]
    );
    assert_eq!(
        block.read_with(&cx, |block, _| block.playlist_counter()),
        Some("before 1 of 2".into())
    );
    assert!(
        block.read_with(&cx, |block, _| !block.has_beside(-1) && block.has_beside(1)),
        "none before it, the first after"
    );

    block.update(&mut cx, |block, cx| block.open_neighbor(1, cx));
    testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| block.player().is_known())
    });
    assert_eq!(
        rows(&block, &cx),
        [row(1, "clip.mp4", true), row(2, "tone.m4a", false)]
    );
}

#[gpui::test]
fn all_but_the_one_playing_taken_out_it_plays_alone_as_if_opened_alone(cx: &mut TestAppContext) {
    let (mut cx, block) = playing(cx, &["clip.mp4", "tone.m4a"]);
    assert!(block.update(&mut cx, |block, cx| block.remove_from_playlist(&[2], cx)));
    assert!(!block.read_with(&cx, |block, _| block.has_playlist()));
    assert_eq!(
        block.read_with(&cx, |block, _| block.playlist_counter()),
        None
    );
    assert_eq!(rows(&block, &cx), [row(1, "clip.mp4", true)]);

    // Taken out of the list of it alone, it plays on alone.
    assert!(block.update(&mut cx, |block, cx| block.remove_from_playlist(&[1], cx)));
    assert!(!block.read_with(&cx, |block, _| block.has_playlist()));
    assert_eq!(plays(&block, &cx), "clip.mp4");
}

#[gpui::test]
fn saves_its_playlist_to_be_read_back_and_says_why_not(cx: &mut TestAppContext) {
    let (mut cx, block) = playing(cx, &["clip.mp4", "tone.m4a"]);
    let folder = test_folder("playlist-saved");
    fs::create_dir_all(&folder).unwrap();
    let saved = folder.join("both.m3u8");
    // The one there is replaced, not written over: a hard link keeps it.
    let before = folder.join("before.m3u8");
    fs::write(&saved, "clip.mp4\n").unwrap();
    fs::hard_link(&saved, &before).unwrap();
    block.update(&mut cx, |block, cx| {
        block.save_playlist(saved.clone(), cx).detach()
    });
    cx.run_until_parked();
    let both = [
        Source::File(fixture("clip.mp4")),
        Source::File(fixture("tone.m4a")),
    ];
    assert_eq!(playlist_file::read(&saved).unwrap(), both);
    assert_eq!(fs::read_to_string(&before).unwrap(), "clip.mp4\n");
    assert_eq!(
        fs::read_to_string(&saved).unwrap(),
        playlist_file::to_m3u(&both, &folder),
        "each from its folder"
    );
    assert_eq!(
        block.read_with(&cx, |block, _| block.noted()),
        Some("Saved its playlist".into())
    );
    let recent = cx.update(|_, cx| recents::FILES.list(cx));
    assert!(recent.contains(&saved.display().to_string()), "{recent:?}");

    let nowhere = folder.join("gone").join("both.m3u8");
    block.update(&mut cx, |block, cx| {
        block.save_playlist(nowhere.clone(), cx).detach()
    });
    cx.run_until_parked();
    assert!(!nowhere.exists());
    let noted = block.read_with(&cx, |block, _| block.noted()).unwrap();
    assert!(noted.starts_with("Can't save its playlist"), "{noted}");
}

/// That it's saved is a change, which a block that hides its notes doesn't
/// say. That it can't be saved shows all the same.
#[gpui::test]
fn with_notes_hidden_says_only_why_its_playlist_isnt_saved(cx: &mut TestAppContext) {
    let (mut cx, block) = playing(cx, &["clip.mp4", "tone.m4a"]);
    let folder = test_folder("playlist-saved-quietly");
    fs::create_dir_all(&folder).unwrap();
    let saved = folder.join("both.m3u8");
    block.update(&mut cx, |block, cx| {
        let shown = OverVideo {
            notes: false,
            ..OverVideo::default()
        };
        block.set_over_video(shown, cx);
        block.save_playlist(saved.clone(), cx).detach();
    });
    cx.run_until_parked();
    assert!(saved.exists());
    assert_eq!(block.read_with(&cx, |block, _| block.noted()), None);

    let nowhere = folder.join("gone").join("both.m3u8");
    block.update(&mut cx, |block, cx| {
        block.save_playlist(nowhere, cx).detach()
    });
    cx.run_until_parked();
    let noted = block.read_with(&cx, |block, _| block.noted()).unwrap();
    assert!(noted.starts_with("Can't save its playlist"), "{noted}");
}

#[gpui::test]
fn a_sound_file_runs_into_the_file_next_in_its_playlist_once_edited(cx: &mut TestAppContext) {
    let (mut cx, block) = playing(cx, &["tune.flac", "western-tags.wav"]);
    testing::wait_until(&mut cx, |cx| ahead(&block, cx).is_some());
    assert_eq!(ahead(&block, &mut cx), Some("western-tags.wav".into()));

    // Another put next is opened ahead in its place, at once.
    add(&block, &["tone.m4a"], Some(2), &mut cx);
    assert_eq!(opened(&block, &cx), Some("tone.m4a".into()));
    // Moved away, the next is opened in its place.
    block.update(&mut cx, |block, cx| block.move_in_playlist(&[2], 3, cx));
    assert_eq!(opened(&block, &cx), Some("western-tags.wav".into()));

    // None next, none.
    block.update(&mut cx, |block, cx| {
        block.remove_from_playlist(&[3], cx);
        block.remove_from_playlist(&[2], cx);
    });
    assert_eq!(opened(&block, &cx), None, "nothing to run into");
}

/// The file `block` has opened ahead, ticked once, by name.
fn ahead(block: &Entity<Block>, cx: &mut TestAppContext) -> Option<String> {
    block.update(cx, |block, cx| block.background_tick(cx));
    opened(block, cx)
}

/// The file `block` has opened ahead, by name.
fn opened(block: &Entity<Block>, cx: &TestAppContext) -> Option<String> {
    block.read_with(cx, |block, _| {
        block.opened_ahead().map(|(source, _, _)| source.name())
    })
}

/// What events see of its playlist is what `block.playlist.ls` lists, made
/// once for all of them, till it's another: an edit, or the next playing.
#[gpui::test]
fn events_share_one_listing_of_it_till_it_changes(cx: &mut TestAppContext) {
    let (mut cx, block) = playing(cx, &["clip.mp4", "clip-subs.mkv"]);
    let seen = |cx: &VisualTestContext| {
        block.read_with(cx, |block, _| {
            let seen = block.seen().playlist;
            assert_eq!(*seen, listed(&block.playlist_rows()));
            assert_eq!(block.seen().playlist, seen);
            assert!(Arc::ptr_eq(&block.seen().playlist, &seen), "made again");
            seen
        })
    };
    let first = seen(&cx);
    block.update(&mut cx, |block, cx| block.change_volume(-0.1, cx));
    assert!(Arc::ptr_eq(&seen(&cx), &first), "not for its volume");
    add(&block, &["tone.m4a"], None, &mut cx);
    let edited = seen(&cx);
    assert_ne!(edited, first);
    assert!(pick(&block, 2, &mut cx));
    assert_ne!(seen(&cx), edited);
}
