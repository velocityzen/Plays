use std::fs;
use std::path::{Path, PathBuf};

use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::json;

use crate::api::{self, Invocation};
use crate::block::Block;
use crate::block::osd::Osd;
use crate::media::added::{Added, AddedKind};
use crate::media::tracks::TrackKind;
use crate::player_window::PlayerWindowHandle;
use crate::testing::{self, fixture};

/// The block `window` opens `path` in, once it's open.
fn opened(window: PlayerWindowHandle, path: PathBuf, cx: &mut VisualTestContext) -> Entity<Block> {
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(vec![path], cx)
        })
        .unwrap();
    let started = testing::wait_until(cx, |cx| testing::all_started(window, 1, cx));
    assert!(started, "it opens");
    window
        .read_with(cx, |player_window, _| player_window.players()[0].clone())
        .unwrap()
}

/// The note `block` shows, if any.
fn noted(block: &Entity<Block>, cx: &TestAppContext) -> Option<String> {
    block.read_with(cx, |view, _| match &view.osd {
        Some((Osd::Text(text), _)) => Some(text.to_string()),
        _ => None,
    })
}

/// Whether `block` comes to play track `index` of `kind`, noting `note`.
fn plays(
    block: &Entity<Block>,
    kind: TrackKind,
    index: usize,
    note: &str,
    cx: &mut VisualTestContext,
) -> bool {
    testing::wait_until(cx, |cx| {
        let playing = block.read_with(cx, |view, _| {
            view.player()
                .info()
                .is_some_and(|info| info.selected(kind) == Some(index))
        });
        playing && noted(block, cx).as_deref() == Some(note)
    })
}

/// What `block` keeps with its file: the files added and the audio and
/// subtitles picked.
fn kept(block: &Entity<Block>, cx: &TestAppContext) -> (Vec<Added>, Option<usize>, bool) {
    block.read_with(cx, |view, _| {
        let kept = view.progress().unwrap().kept;
        (
            kept.added,
            kept.picked.audio,
            kept.picked.subtitles.is_some(),
        )
    })
}

/// The labels of `block`'s tracks of `kind`.
fn labels(block: &Entity<Block>, kind: TrackKind, cx: &TestAppContext) -> Vec<String> {
    block.read_with(cx, |view, _| {
        view.player().info().map_or_else(Vec::new, |info| {
            info.tracks(kind)
                .enumerate()
                .map(|(number, track)| track.label(number + 1))
                .collect()
        })
    })
}

/// A copy of `clip.srt` called `name`, in a folder of the test's own.
fn subtitles_elsewhere(test: &str, name: &str) -> PathBuf {
    let folder = crate::files::test_folder(test);
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    fs::copy(fixture("clip.srt"), &path).unwrap();
    path
}

/// Play `path` instead in `block`, once it's open.
fn play_instead(block: &Entity<Block>, path: &Path, cx: &mut VisualTestContext) {
    block.update(cx, |view, cx| view.play_instead(path.to_owned(), cx));
    open(block, path, cx);
}

/// Wait for `block` to open `path`.
fn open(block: &Entity<Block>, path: &Path, cx: &mut VisualTestContext) {
    let known = testing::wait_until(cx, |cx| {
        block.read_with(cx, |view, _| {
            view.player().is_known()
                && view.player().source() == &crate::media::Source::File(path.to_owned())
        })
    });
    assert!(known, "{} opens", path.display());
}

#[gpui::test]
fn a_sound_file_added_plays_and_is_added_again_as_its_video_opens_again(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let video = fixture("clip-one-key.mp4");
    let block = opened(window, video.clone(), &mut cx);
    assert!(labels(&block, TrackKind::Audio, &cx).is_empty(), "none");

    let tone = fixture("tone.m4a");
    block.update(&mut cx, |view, cx| {
        view.add_file(tone.clone(), TrackKind::Audio, cx)
    });
    assert!(plays(
        &block,
        TrackKind::Audio,
        1,
        "Added tone.m4a",
        &mut cx
    ));
    let added = vec![Added {
        path: tone,
        kind: AddedKind::Audio,
    }];
    assert_eq!(kept(&block, &cx), (added.clone(), Some(1), false));

    // Not with another file.
    play_instead(&block, &fixture("clip.mp4"), &mut cx);
    assert_eq!(labels(&block, TrackKind::Audio, &cx), ["Track 1"]);
    assert_eq!(kept(&block, &cx).0, []);
    // With its own, again, picked.
    play_instead(&block, &video, &mut cx);
    let again = testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| {
            view.player()
                .info()
                .is_some_and(|info| info.audio_track == Some(1) && info.has_audio)
        })
    });
    assert!(again, "added again, playing");
    assert_eq!(labels(&block, TrackKind::Audio, &cx), ["tone.m4a"]);
    assert_eq!(kept(&block, &cx), (added, Some(1), false));

    // Another file played while it's looked at: not added to that.
    let languages = fixture("clip-languages.mkv");
    block.update(&mut cx, |view, cx| {
        view.add_file(fixture("tune.flac"), TrackKind::Audio, cx);
        view.play_instead(languages.clone(), cx);
    });
    open(&block, &languages, &mut cx);
    cx.run_until_parked();
    assert_eq!(labels(&block, TrackKind::Audio, &cx), ["English", "German"]);
    assert_eq!(kept(&block, &cx).0, []);
    let note = noted(&block, &cx);
    assert!(
        note.as_deref().is_none_or(|note| !note.contains("tune")),
        "{note:?}"
    );
}

#[gpui::test]
fn a_subtitle_file_from_anywhere_shows_added_by_its_path(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let block = opened(window, fixture("clip-one-key.mp4"), &mut cx);
    let other = subtitles_elsewhere("adding-subtitles", "Commentary.en.srt");
    let id = block.read_with(&cx, |view, _| view.id().to_string());

    let add = Invocation::new("block.subtitles.add_file")
        .on_block(&id)
        .with_args(json!({"path": other}));
    TestAppContext::update(&cx, |cx| api::run(add, cx)).unwrap();
    assert!(plays(
        &block,
        TrackKind::Subtitle,
        1,
        "Added Commentary.en.srt",
        &mut cx
    ));
    assert!(block.read_with(&cx, |view, _| view.shows_subtitles()));
    assert_eq!(
        labels(&block, TrackKind::Subtitle, &cx),
        ["English – Commentary"]
    );
    let added = vec![Added {
        path: other,
        kind: AddedKind::Subtitles,
    }];
    assert_eq!(kept(&block, &cx), (added, None, true));

    // By a path of its own, it's told to give the whole of it.
    let relative = Invocation::new("block.subtitles.add_file")
        .on_block(&id)
        .with_args(json!({"path": "Commentary.en.srt"}));
    let why = TestAppContext::update(&cx, |cx| api::run(relative, cx)).unwrap_err();
    assert!(
        matches!(&why, api::Error::BadArgs { message, .. } if message.contains("full path")),
        "{why:?}"
    );
}

#[gpui::test]
fn a_file_without_what_its_added_for_is_noted_and_left_out(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let block = opened(window, fixture("clip.mp4"), &mut cx);
    let (_, audio, subtitles) = kept(&block, &cx);

    block.update(&mut cx, |view, cx| {
        view.add_file(fixture("clip.srt"), TrackKind::Audio, cx)
    });
    let noted_why = testing::wait_until(&mut cx, |cx| {
        noted(&block, cx).as_deref()
            == Some("Can't add clip.srt: it has no sound FFmpeg can decode")
    });
    assert!(noted_why, "{:?}", noted(&block, &cx));
    assert_eq!(kept(&block, &cx), (Vec::new(), audio, subtitles));
    assert_eq!(labels(&block, TrackKind::Audio, &cx), ["Track 1"]);
}

#[gpui::test]
fn asked_for_a_file_adds_the_one_picked_and_none_cancelled(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let block = opened(window, fixture("clip-one-key.mp4"), &mut cx);
    let id = block.read_with(&cx, |view, _| view.id().to_string());
    let ask = || Invocation::new("block.audio.add_file").on_block(&id);

    TestAppContext::update(&cx, |cx| api::run(ask(), cx)).unwrap();
    cx.run_until_parked();
    let tone = fixture("tone.m4a");
    cx.simulate_paths_selection(|options| {
        assert!(options.files && !options.directories && !options.multiple);
        assert_eq!(options.prompt.as_ref().map(AsRef::as_ref), Some("Add"));
        Some(vec![tone.clone()])
    });
    assert!(plays(
        &block,
        TrackKind::Audio,
        1,
        "Added tone.m4a",
        &mut cx
    ));

    TestAppContext::update(&cx, |cx| api::run(ask(), cx)).unwrap();
    cx.run_until_parked();
    cx.simulate_paths_selection(|_| None);
    cx.run_until_parked();
    assert_eq!(labels(&block, TrackKind::Audio, &cx), ["tone.m4a"]);
    assert_eq!(kept(&block, &cx).0.len(), 1, "none more");
}
