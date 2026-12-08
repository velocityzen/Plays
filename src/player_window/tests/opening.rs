use std::fs;
use std::path::PathBuf;

use gpui::{Bounds, Pixels, TestAppContext, px, size};
use serde_json::json;

use super::*;
use crate::api::{self, Invocation};
use crate::files::test_folder;
use crate::player_window::TOOLBAR_SPACE;
use crate::player_window::fit::FIT_POLL;
use crate::player_window::tests::playlist::{at, open_in_turn, playing, plays, step};
use crate::settings::Save;
use crate::testing::{self, fixture};
use crate::ui::theme::layout::WINDOW_MIN_SIZE;

fn file(name: &str) -> Source {
    Source::File(PathBuf::from(name))
}

fn one(name: &str) -> Listed {
    Listed::One(file(name))
}

fn list(from: &str, names: &[&str]) -> Listed {
    Listed::List {
        from: Some(PathBuf::from(from)),
        sources: names.iter().map(|name| file(name)).collect(),
    }
}

fn block(first: &str, playlist: &[&str], from: Option<&str>) -> ToOpen {
    ToOpen {
        source: file(first),
        playlist: playlist.iter().map(|name| file(name)).collect(),
        from: from.map(PathBuf::from),
    }
}

#[test]
fn a_playlist_file_opens_in_a_block_of_its_own_beside_the_rest() {
    let listed = vec![
        one("a.mp4"),
        list("l.m3u", &["b.mp3", "c.mp3"]),
        one("d.mp4"),
    ];
    assert_eq!(
        to_blocks(listed),
        [
            block("a.mp4", &[], None),
            block("b.mp3", &["b.mp3", "c.mp3"], Some("l.m3u")),
            block("d.mp4", &[], None),
        ]
    );
}

#[test]
fn in_turn_a_playlist_file_s_files_play_among_the_rest() {
    let listed = vec![one("a.mp4"), list("l.m3u", &["b.mp3", "c.mp3"])];
    assert_eq!(
        to_blocks_as_playlist(listed),
        Some(block("a.mp4", &["a.mp4", "b.mp3", "c.mp3"], None))
    );
    // Alone, it's the playlist file that's noted as opened.
    assert_eq!(
        to_blocks_as_playlist(vec![list("l.m3u", &["b.mp3", "c.mp3"])]),
        Some(block("b.mp3", &["b.mp3", "c.mp3"], Some("l.m3u")))
    );
    assert_eq!(to_blocks_as_playlist(Vec::new()), None);
}

#[test]
fn playlist_files_are_read_folders_listed_and_the_rest_left_alone() {
    let dir = test_folder("opening-playlists");
    let album = dir.join("album");
    fs::create_dir_all(&album).unwrap();
    for name in ["1.mp3", "2.mp4"] {
        fs::write(album.join(name), b"").unwrap();
    }
    let playlist = dir.join("list.pls");
    fs::write(
        &playlist,
        "[playlist]\nFile1=album/2.mp4\nFile2=album/1.mp3\n",
    )
    .unwrap();
    let empty = dir.join("empty.m3u");
    fs::write(&empty, "#EXTM3U\n").unwrap();
    let hls = dir.join("live.m3u8");
    fs::write(&hls, "#EXTM3U\n#EXT-X-TARGETDURATION:6\nsegment.ts\n").unwrap();
    let stream = Source::Url("https://cdn.example/live/index.m3u8".to_owned());

    let given = [&album, &playlist, &empty, &hls].map(|path| Source::File(path.clone()));
    let mut sources = given.to_vec();
    sources.push(stream.clone());
    assert_eq!(
        expand(sources, Some(file_types::Kind::Audio)),
        [
            Listed::One(Source::File(album.join("1.mp3"))),
            Listed::List {
                from: Some(playlist),
                sources: vec![
                    Source::File(album.join("2.mp4")),
                    Source::File(album.join("1.mp3")),
                ],
            },
            Listed::One(Source::File(empty)),
            Listed::One(Source::File(hls)),
            Listed::One(stream),
        ]
    );
}

#[gpui::test]
fn a_playlist_file_plays_what_it_lists_in_turn_in_a_block_of_its_own(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let dir = test_folder("playlist-file-opened");
    std::fs::create_dir_all(&dir).unwrap();
    let list = dir.join("list.m3u");
    let lines = ["clip-subs.mkv", "tone.m4a"].map(|name| fixture(name).display().to_string());
    std::fs::write(&list, format!("#EXTM3U\n{}\n", lines.join("\n"))).unwrap();

    // Whatever Settings say of several files.
    let block = open_in_turn(window, &mut cx, vec![list.clone()]);
    assert_eq!(at(&block, &cx), playing("clip-subs.mkv", Some("1 of 2")));
    step(&block, &mut cx, 1);
    plays(&block, &mut cx);
    assert_eq!(at(&block, &cx), playing("tone.m4a", Some("2 of 2")));
    let noted = cx.update(|_, cx| recents::FILES.list(cx));
    assert!(
        noted.contains(&list.display().to_string()),
        "the playlist is noted as opened: {noted:?}"
    );
}

/// Each player window open, where it is, and the files its blocks play,
/// once they're known.
fn windows_playing(
    cx: &mut TestAppContext,
) -> Vec<(PlayerWindowHandle, Bounds<Pixels>, Vec<String>)> {
    cx.update(|cx| {
        let windows: Vec<PlayerWindowHandle> = (cx.windows().into_iter())
            .filter_map(PlayerWindowHandle::of)
            .collect();
        windows
            .into_iter()
            .filter_map(|handle| {
                let bounds = cx
                    .update_window(*handle, |_, window, _| window.bounds())
                    .ok()?;
                let files = (handle.read(cx).ok()?.blocks.iter())
                    .map(|block| block.read(cx))
                    .filter(|block| block.player().is_known())
                    .filter_map(|block| block.file()?.file_name())
                    .map(|name| name.to_string_lossy().into_owned())
                    .collect();
                Some((handle, bounds, files))
            })
            .collect()
    })
}

/// The files each player window plays once `count` are known, sorted, as
/// the windows may be listed in any order.
fn playing_in_windows(cx: &mut TestAppContext, count: usize) -> Vec<Vec<String>> {
    let mut playing = Vec::new();
    let known = testing::wait_until(cx, |cx| {
        playing = (windows_playing(cx).into_iter())
            .map(|(_, _, files)| files)
            .collect();
        playing.sort();
        playing.iter().map(Vec::len).sum::<usize>() == count
    });
    assert!(known, "{count} open: {playing:?}");
    playing
}

#[gpui::test]
fn several_files_open_in_a_window_each_as_settings_say(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.several_files = SeveralFiles::Windows);
    });
    let files = ["clip.mp4", "clip-subs.mkv", "clip-ip.mkv"];
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(files.map(fixture).to_vec(), cx)
        })
        .unwrap();
    assert_eq!(
        playing_in_windows(&mut cx, 3),
        [["clip-ip.mkv"], ["clip-subs.mkv"], ["clip.mp4"]]
    );
    let windows = windows_playing(&mut cx);
    let here = windows.iter().find(|(handle, _, _)| *handle == window);
    assert_eq!(
        here.map(|(_, _, files)| files.as_slice()),
        Some(["clip.mp4".to_owned()].as_slice()),
        "the first in the window it was opened in"
    );
    let corners: Vec<_> = windows.iter().map(|(_, bounds, _)| bounds.origin).collect();
    for (index, corner) in corners.iter().enumerate() {
        assert!(
            !corners[..index].contains(corner),
            "each beside the one before, not over it: {corners:?}"
        );
    }
    // Each sized for its video once that's known.
    cx.executor().advance_clock(FIT_POLL);
    cx.run_until_parked();
    let fitted = size(
        px(160.).max(WINDOW_MIN_SIZE.width),
        (px(120.) + TOOLBAR_SPACE).max(WINDOW_MIN_SIZE.height),
    );
    for (_, bounds, files) in windows_playing(&mut cx) {
        assert_eq!(bounds.size, fitted, "{files:?}");
    }

    // One opened in a window playing opens in one of its own too, that
    // one left as it is, not sized again.
    let resized = size(px(900.), px(700.));
    cx.simulate_resize(resized);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("tone.m4a")], cx)
        })
        .unwrap();
    assert_eq!(playing_in_windows(&mut cx, 4).len(), 4);
    cx.executor().advance_clock(FIT_POLL);
    cx.run_until_parked();
    assert_eq!(cx.update(|window, _| window.bounds().size), resized);

    // Together, as the command line may say, it opens beside it.
    let name = window
        .read_with(&cx, |player_window, _| player_window.id().to_string())
        .unwrap();
    let together = Invocation::new("app.open")
        .with_args(json!({"urls": [fixture("clip.mp4")], "several_files": "together"}))
        .in_window(name);
    TestAppContext::update(&cx, |cx| api::run(together, cx)).unwrap();
    let playing = playing_in_windows(&mut cx, 5);
    assert_eq!(playing.len(), 4, "{playing:?}");
    assert!(playing.contains(&vec!["clip.mp4".to_owned(), "clip.mp4".to_owned()]));
}
