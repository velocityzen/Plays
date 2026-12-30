use std::fs;
use std::path::PathBuf;
use std::slice;

use gpui::{
    Bounds, EntityId, Modifiers, Pixels, Point, TestAppContext, VisualTestContext, point, px, size,
};
use serde_json::json;

use super::*;
use crate::api::{self, Invocation};
use crate::files::test_folder;
use crate::player_window::TOOLBAR_SPACE;
use crate::player_window::fit::FIT_POLL;
use crate::player_window::tests::in_front;
use crate::player_window::tests::playlist::{at, open_in_turn, playing, plays, step};
use crate::settings::Save;
use crate::testing::{self, find, fixture};
use ui::theme::layout::WINDOW_MIN_SIZE;

fn file(name: &str) -> Source {
    Source::File(PathBuf::from(name))
}

fn one(name: &str) -> Listed {
    Listed::One(file(name))
}

fn list(from: &str, names: &[&str]) -> Listed {
    Listed::List {
        from: file(from),
        sources: names.iter().map(|name| file(name)).collect(),
    }
}

fn block(first: &str, playlist: &[&str], from: Option<&str>) -> ToOpen {
    ToOpen {
        source: file(first),
        playlist: playlist.iter().map(|name| file(name)).collect(),
        from: from.map(file),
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
                from: Source::File(playlist),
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

/// What's played lately once `source` has opened in a new block of
/// `window`, and that block.
fn noted_once_opened(
    window: PlayerWindowHandle,
    cx: &mut VisualTestContext,
    source: Source,
) -> (Vec<String>, Entity<Block>) {
    let players = |cx: &TestAppContext| {
        window
            .read_with(cx, |player_window, _| player_window.all_blocks())
            .unwrap()
    };
    let before = players(cx).len();
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_sources(vec![source], cx)
        })
        .unwrap();
    testing::wait_until(cx, |cx| {
        let opened = |block: &Entity<Block>| {
            block.read_with(cx, |block, _| {
                let player = block.player();
                player.is_known() || player.error().is_some()
            })
        };
        players(cx).len() > before && players(cx).iter().all(opened)
    });
    let noted = cx.update(|_, cx| recents::FILES.list(cx));
    (noted, players(cx).pop().unwrap())
}

/// A stream opened is noted by its URL, one that can't be played too, as
/// a file is, to try again.
#[gpui::test]
fn a_stream_opened_is_noted_by_its_url_playing_or_not(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let folder = fixture("clip.mp4").parent().unwrap().to_owned();
    let at = media::testing::http::serve(folder, None);
    let [plays, fails] = ["clip.mp4", "none.mp4"].map(|name| format!("http://{at}/{name}"));

    let (noted, block) = noted_once_opened(window, &mut cx, Source::Url(plays.clone()));
    assert!(block.read_with(&cx, |block, _| block.player().is_known()));
    assert_eq!(noted, slice::from_ref(&plays));

    let (noted, block) = noted_once_opened(window, &mut cx, Source::Url(fails.clone()));
    assert!(block.read_with(&cx, |block, _| block.player().error().is_some()));
    assert_eq!(noted, [fails, plays]);
}

/// A playlist opened by its URL is noted by that, as a playlist file is by
/// its path, and not by the first it lists; and then each stream it goes
/// on to.
#[gpui::test]
fn a_playlist_from_the_network_is_noted_by_its_url(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let folder = fixture("clip.mp4").parent().unwrap().to_owned();
    let list = "#EXTM3U\nclip-subs.mkv\ntone.m4a\n";
    let at = media::testing::http::serve_made(folder, move |path| {
        path.ends_with("list.m3u").then(|| list.as_bytes().to_vec())
    });
    let [playlist, first, second] =
        ["list.m3u", "clip-subs.mkv", "tone.m4a"].map(|name| format!("http://{at}/{name}"));

    let (noted, block) = noted_once_opened(window, &mut cx, Source::Url(playlist.clone()));
    let source =
        |cx: &VisualTestContext| block.read_with(cx, |block, _| block.player().source().clone());
    assert_eq!(source(&cx), Source::Url(first));
    assert_eq!(noted, slice::from_ref(&playlist));

    step(&block, &mut cx, 1);
    assert_eq!(source(&cx), Source::Url(second.clone()));
    let noted = cx.update(|_, cx| recents::FILES.list(cx));
    assert_eq!(noted, [second, playlist]);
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
    testing::wait_until(cx, |cx| {
        playing = (windows_playing(cx).into_iter())
            .map(|(_, _, files)| files)
            .collect();
        playing.sort();
        playing.iter().map(Vec::len).sum::<usize>() == count
    });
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

/// Open `files` into `window` beside the blocks there, and wait until it
/// has `count` blocks, each known.
fn open_beside(
    window: PlayerWindowHandle,
    cx: &mut VisualTestContext,
    files: &[&str],
    count: usize,
) {
    let paths = files.iter().map(|file| fixture(file)).collect();
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    testing::wait_until(cx, |cx| {
        window
            .read_with(cx, |player_window, cx| {
                player_window.blocks.len() == count
                    && (player_window.blocks.iter()).all(|block| block.read(cx).player().is_known())
            })
            .unwrap()
    });
}

/// Whether each of the window's blocks plays.
fn playing_blocks(window: PlayerWindowHandle, cx: &TestAppContext) -> Vec<bool> {
    window
        .read_with(cx, |player_window, cx| {
            (player_window.blocks.iter())
                .map(|block| block.read(cx).player().is_playing())
                .collect()
        })
        .unwrap()
}

#[gpui::test]
fn what_opens_comes_in_front_of_the_blocks_there_for_the_keys_to_go_to(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.autoplay = false));
    crate::player_window::tests::open(window, &mut cx, &["clip.mp4"], false);
    assert_eq!(in_front(window, &cx), Some(0));
    open_beside(window, &mut cx, &["clip-ip.mkv", "tone.m4a"], 3);
    assert_eq!(in_front(window, &cx), Some(1), "the first of those opened");
    testing::press(&mut cx, "space");
    testing::wait_until(&mut cx, |cx| {
        playing_blocks(window, cx) == [false, true, false]
    });
    // As if it were clicked: back is the one in front before.
    window
        .update(&mut cx, |player_window, _, cx| player_window.back_block(cx))
        .unwrap();
    assert_eq!(in_front(window, &cx), Some(0));
}

/// The window's blocks, in its order.
fn block_ids(window: PlayerWindowHandle, cx: &TestAppContext) -> Vec<EntityId> {
    window
        .read_with(cx, |player_window, _| {
            (player_window.blocks.iter())
                .map(Entity::entity_id)
                .collect()
        })
        .unwrap()
}

/// The block in front of `window`.
fn front(window: PlayerWindowHandle, cx: &TestAppContext) -> Option<EntityId> {
    window
        .read_with(cx, |player_window, _| player_window.active)
        .unwrap()
}

/// Open `files` in `window` at once, as files dropped together are; their
/// blocks, in the order they opened.
fn open_together(
    window: PlayerWindowHandle,
    cx: &mut VisualTestContext,
    files: &[&str],
) -> Vec<EntityId> {
    let there = block_ids(window, cx);
    let paths = files.iter().map(|file| fixture(file)).collect();
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    cx.run_until_parked();
    let opened: Vec<EntityId> = (block_ids(window, cx).into_iter())
        .filter(|id| !there.contains(id))
        .collect();
    assert_eq!(opened.len(), files.len(), "each in a block of its own");
    opened
}

#[gpui::test]
fn closing_what_opened_together_goes_through_it_in_order_the_newest_first(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.several_files = SeveralFiles::Together
        });
    });
    let files = ["clip.mp4", "clip-ip.mkv", "tone.m4a", "clip.mp4"];
    let older = open_together(window, &mut cx, &files);
    let newer = open_together(window, &mut cx, &files);
    assert_eq!(
        front(window, &cx),
        Some(newer[0]),
        "the first of those opened"
    );

    let mut fronts = Vec::new();
    for _ in 0..older.len() + newer.len() {
        fronts.extend(front(window, &cx));
        testing::press(&mut cx, "secondary-w");
    }
    assert_eq!(fronts, [newer, older].concat(), "not from the other end");
    assert!(block_ids(window, &cx).is_empty());
}

/// A folder of `count` videos, of which none plays: just the names matter.
fn folder_of(name: &str, count: usize) -> PathBuf {
    let folder = test_folder(name);
    fs::create_dir_all(&folder).unwrap();
    for number in 0..count {
        fs::write(folder.join(format!("{number:03}.mp4")), b"").unwrap();
    }
    folder
}

/// A folder's files open at once up to a limit, and past it in turn in one
/// block that says so, whichever way Settings have several open at once.
#[gpui::test]
fn a_folder_of_too_many_files_opens_as_a_playlist(cx: &mut TestAppContext) {
    let (few, many) = (folder_of("opening-few", 32), folder_of("opening-many", 33));
    // The first of them plays: failing, it would say so in place of that.
    let first = fs::read_dir(&many)
        .unwrap()
        .map(|file| file.unwrap().path());
    fs::copy(fixture("clip.mp4"), first.min().unwrap()).unwrap();
    let (window, mut cx) = testing::start(cx);
    let open = |folder: &PathBuf, several, cx: &mut VisualTestContext| {
        cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.several_files = several));
        window
            .update(cx, |player_window, _, cx| {
                player_window.open_paths(vec![folder.clone()], cx)
            })
            .unwrap();
        cx.run_until_parked();
    };
    let noted = |cx: &mut VisualTestContext| {
        window
            .read_with(cx, |player_window, cx| {
                player_window.blocks.last().unwrap().read(cx).noted()
            })
            .unwrap()
    };
    open(&few, SeveralFiles::Together, &mut cx);
    assert_eq!(playlists(window, &cx), [1; 32], "each alone");
    assert_eq!(noted(&mut cx), None);

    let said = "33 files are too many to open at once: they play one after another";
    open(&many, SeveralFiles::Together, &mut cx);
    let all = playlists(window, &cx);
    assert_eq!((all.len(), all[32]), (33, 33), "one more, playing them all");
    assert_eq!(noted(&mut cx), Some(said.into()));

    // In windows, in one, beside this one.
    open(&many, SeveralFiles::Windows, &mut cx);
    let windows = player_windows(&cx);
    assert_eq!(windows.len(), 2);
    assert_eq!(playlists(windows[1], &cx), [33]);

    // In turn, as asked: nothing to say.
    open(&many, SeveralFiles::Playlist, &mut cx);
    assert_eq!(playlists(window, &cx).last(), Some(&33));
    assert_eq!(noted(&mut cx), None);
}

/// Files that open together have their folder listed once for them all, as
/// a link in it, followed at each listing, tells.
#[cfg(unix)]
#[gpui::test]
fn files_that_open_together_share_the_listing_of_their_folder(cx: &mut TestAppContext) {
    let folder = folder_of("opening-shared", 4);
    let link = folder.join("004.mp4");
    std::os::unix::fs::symlink(folder.join("000.mp4"), &link).unwrap();
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![folder.clone()], cx)
        })
        .unwrap();
    cx.run_until_parked();
    let blocks = window.read_with(&cx, |player_window, _| player_window.all_blocks().len());
    assert_eq!(blocks.unwrap(), 5);
    testing::wait_until(&mut cx, |cx| {
        let blocks = window.read_with(cx, |player_window, _| player_window.all_blocks());
        (blocks.unwrap().iter())
            .all(|block| block.read_with(cx, |block, _| block.knows_neighbors()))
    });
    let followed = media::source::FOLLOWED.lock().unwrap();
    let times = followed.iter().filter(|path| **path == link).count();
    assert_eq!(
        times, 2,
        "as the folder opens, and for the files beside each"
    );
}

/// Choose `files` in the open panel of `window`, as File → Open shows it;
/// with none, cancel it.
fn choose(window: PlayerWindowHandle, cx: &mut VisualTestContext, files: &[&str]) {
    window
        .update(cx, |player_window, _, cx| player_window.prompt_open(cx))
        .unwrap();
    cx.run_until_parked();
    let paths: Vec<PathBuf> = files.iter().map(|file| fixture(file)).collect();
    cx.simulate_paths_selection(|_| (!paths.is_empty()).then_some(paths));
    cx.run_until_parked();
}

/// The player windows open.
fn player_windows(cx: &TestAppContext) -> Vec<PlayerWindowHandle> {
    let windows = cx.windows().into_iter();
    windows.filter_map(PlayerWindowHandle::of).collect()
}

/// How many files each of `window`'s blocks plays in turn.
fn playlists(window: PlayerWindowHandle, cx: &TestAppContext) -> Vec<usize> {
    window
        .read_with(cx, |player_window, cx| {
            (player_window.blocks.iter())
                .map(|block| block.read(cx).playlist_len())
                .collect()
        })
        .unwrap()
}

#[gpui::test]
fn files_chosen_to_open_go_to_a_new_window_where_settings_say_so(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.open_in_new_window = true;
            s.several_files = SeveralFiles::Playlist;
        });
    });
    choose(window, &mut cx, &["clip.mp4"]);
    assert_eq!(player_windows(&cx), [window], "the empty one");
    assert_eq!(playlists(window, &cx), [1]);

    // While that one plays.
    choose(window, &mut cx, &["clip-ip.mkv", "tone.m4a"]);
    let new = (player_windows(&cx).into_iter())
        .find(|other| *other != window)
        .expect("a new window");
    assert_eq!(playlists(new, &cx), [2], "in turn in one block");
    assert_eq!(playlists(window, &cx), [1], "the other as it was");
    let front = cx.update(|_, cx| cx.active_window());
    assert!(front == Some(*new), "brought in front");

    // Cancelled, nothing opens.
    choose(new, &mut cx, &[]);
    assert_eq!(player_windows(&cx).len(), 2);
    assert_eq!(playlists(new, &cx), [2]);
}

#[gpui::test]
fn files_chosen_to_open_go_to_the_window_where_settings_say_nothing_of_new_ones(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    choose(window, &mut cx, &["clip.mp4"]);
    choose(window, &mut cx, &["tone.m4a"]);
    assert_eq!(player_windows(&cx), [window]);
    assert_eq!(playlists(window, &cx), [1, 1], "beside the other");
}

#[gpui::test]
fn opening_nothing_here_leaves_the_block_in_front_as_it_was(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    crate::player_window::tests::open(window, &mut cx, &["clip.mp4", "clip-ip.mkv"], false);
    testing::hover(&mut cx, "block-1");
    assert_eq!(in_front(window, &cx), Some(1));

    // A folder with no media in it.
    let empty = test_folder("opening-nothing");
    fs::create_dir_all(&empty).unwrap();
    fs::write(empty.join("notes.txt"), "not media").unwrap();
    let mut made = window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_as(vec![Source::File(empty.clone())], Opening::default(), cx)
        })
        .unwrap();
    cx.run_until_parked();
    assert!(
        matches!(made.try_recv(), Ok(Some(_))),
        "the folder was looked in"
    );
    assert_eq!(in_front(window, &cx), Some(1), "nothing opened");

    // A window each: those open in windows of their own, in front there.
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.several_files = SeveralFiles::Windows);
    });
    let files = ["tone.m4a"].map(fixture).to_vec();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(files, cx)
        })
        .unwrap();
    let alone = playing_in_windows(&mut cx, 3);
    assert!(alone.contains(&vec!["tone.m4a".to_owned()]), "{alone:?}");
    assert_eq!(in_front(window, &cx), Some(1), "none opened here");
    for (handle, _, files) in windows_playing(&mut cx) {
        if handle != window {
            assert_eq!(
                in_front(handle, &cx),
                Some(0),
                "{files:?} in front in its own"
            );
        }
    }
}

/// Move the mouse to `to`, as the system does.
fn move_to(cx: &mut VisualTestContext, to: Point<Pixels>) {
    cx.simulate_mouse_move(to, None, Modifiers::none());
    cx.run_until_parked();
}

/// A place near the top left of the element tagged `selector`, a block,
/// which it keeps as other blocks open beside it.
fn near_top_left(cx: &mut VisualTestContext, selector: &'static str) -> Point<Pixels> {
    let bounds = find(cx, selector);
    point(bounds.left() + px(24.), bounds.top() + px(60.))
}

#[gpui::test]
fn what_opens_stays_in_front_till_the_mouse_goes_over_another_block(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    crate::player_window::tests::open(window, &mut cx, &["clip.mp4", "clip-ip.mkv"], false);
    // The mouse resting on the first block as another opens.
    let rest = near_top_left(&mut cx, "block-0");
    move_to(&mut cx, rest);
    assert_eq!(in_front(window, &cx), Some(0));
    open_beside(window, &mut cx, &["clip-subs.mkv"], 3);
    assert!(
        find(&mut cx, "block-0").contains(&rest),
        "still over the first"
    );
    assert_eq!(in_front(window, &cx), Some(2));
    move_to(&mut cx, rest + point(px(6.), px(4.)));
    assert_eq!(
        in_front(window, &cx),
        Some(2),
        "moving over the one it rested on"
    );
    testing::hover(&mut cx, "block-2");
    assert_eq!(in_front(window, &cx), Some(2), "over the one that opened");
    move_to(&mut cx, rest);
    assert_eq!(in_front(window, &cx), Some(0), "back over the first");

    open_beside(window, &mut cx, &["tone.m4a"], 4);
    assert_eq!(in_front(window, &cx), Some(3));
    testing::hover(&mut cx, "block-1");
    assert_eq!(in_front(window, &cx), Some(1), "over another");

    // Clicked, the one it rests on comes in front all the same.
    let rest = near_top_left(&mut cx, "block-0");
    move_to(&mut cx, rest);
    open_beside(window, &mut cx, &["clip-chapters.mkv"], 5);
    assert_eq!(in_front(window, &cx), Some(4));
    assert!(find(&mut cx, "block-0").contains(&rest));
    cx.simulate_click(rest, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(in_front(window, &cx), Some(0), "clicked");
}

#[gpui::test]
fn once_what_opened_closes_the_mouse_brings_the_block_it_rests_on_again(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    crate::player_window::tests::open(window, &mut cx, &["clip.mp4", "clip-ip.mkv"], false);
    let rest = near_top_left(&mut cx, "block-1");
    move_to(&mut cx, rest);
    assert_eq!(in_front(window, &cx), Some(1));
    open_beside(window, &mut cx, &["clip-subs.mkv"], 3);
    assert!(
        find(&mut cx, "block-1").contains(&rest),
        "still over the second"
    );
    assert_eq!(in_front(window, &cx), Some(2));
    window
        .update(&mut cx, |player_window, _, cx| {
            let opened = player_window.blocks[2].entity_id();
            player_window.close(opened, cx);
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        in_front(window, &cx),
        Some(0),
        "the first, with none in front"
    );
    move_to(&mut cx, rest + point(px(6.), px(4.)));
    assert_eq!(in_front(window, &cx), Some(1), "the one it rests on");
}

#[gpui::test]
fn a_block_put_in_front_from_the_keys_after_still_gives_way_to_the_mouse(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    crate::player_window::tests::open(window, &mut cx, &["clip.mp4", "clip-ip.mkv"], false);
    let rest = near_top_left(&mut cx, "block-0");
    move_to(&mut cx, rest);
    open_beside(window, &mut cx, &["clip-subs.mkv"], 3);
    assert_eq!(in_front(window, &cx), Some(2));
    testing::press(&mut cx, "secondary-[");
    assert_eq!(
        in_front(window, &cx),
        Some(1),
        "the one before, from the keys"
    );
    move_to(&mut cx, rest + point(px(6.), px(4.)));
    assert_eq!(
        in_front(window, &cx),
        Some(0),
        "the mouse moved over the first"
    );

    // As if clicked: no ring round what opens, nor round the one before.
    testing::press(&mut cx, "secondary-]");
    assert!(testing::shows(&mut cx, "focus-ring"));
    open_beside(window, &mut cx, &["tone.m4a"], 4);
    assert_eq!(in_front(window, &cx), Some(3));
    assert!(!testing::shows(&mut cx, "focus-ring"));
}
