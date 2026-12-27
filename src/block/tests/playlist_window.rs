use gpui::{TestAppContext, VisualTestContext, WindowHandle, px, size};
use serde_json::Value;

use super::*;
use crate::api::events::{self, Scope};
use crate::api::{self, Error, Invocation};
use crate::player_window::PlayerWindowHandle;
use crate::testing::{self, fixture};

/// A window playing `files`, each in a block of its own, and the blocks.
fn playing(
    cx: &mut TestAppContext,
    files: &[&str],
) -> (VisualTestContext, PlayerWindowHandle, Vec<Entity<Block>>) {
    let (window, mut cx) = testing::start(cx);
    let paths = files.iter().map(|file| fixture(file)).collect();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        testing::tick_and_check_started(window, files.len(), cx)
    });
    let blocks = window
        .read_with(&cx, |player_window, _| player_window.all_blocks())
        .unwrap();
    (cx, window, blocks)
}

/// Run `command` on `block`, what it hands back once it has settled.
fn run(cx: &mut VisualTestContext, command: &str, block: &Entity<Block>) -> Result<Value, Error> {
    let name = block.read_with(cx, |block, _| block.id().to_string());
    run_named(cx, command, &name)
}

/// Run `command` on the block `name`, what it hands back once it has
/// settled.
fn run_named(cx: &mut VisualTestContext, command: &str, name: &str) -> Result<Value, Error> {
    let done = TestAppContext::update(cx, |cx| {
        api::run(Invocation::new(command).on_block(name), cx)
    });
    cx.run_until_parked();
    done
}

/// The playlist windows open.
fn playlists(cx: &VisualTestContext) -> Vec<WindowHandle<PlaylistWindowView>> {
    cx.windows()
        .into_iter()
        .filter_map(|window| window.downcast::<PlaylistWindowView>())
        .collect()
}

/// Whether `block` says its playlist window is open.
fn shows(cx: &VisualTestContext, block: &Entity<Block>) -> bool {
    block.read_with(cx, |block, _| block.shows_playlist_window())
}

/// The block each playlist window shows, by its id.
fn shown(cx: &mut VisualTestContext) -> Vec<String> {
    playlists(cx)
        .into_iter()
        .map(|playlist| {
            playlist
                .read_with(cx, |view, cx| {
                    let block = view.block.upgrade().expect("its block");
                    block.read(cx).id().to_string()
                })
                .unwrap()
        })
        .collect()
}

#[gpui::test]
fn opens_beside_its_window_and_closes_as_turned(cx: &mut TestAppContext) {
    let (mut cx, window, blocks) = playing(cx, &["clip.mp4"]);
    let block = &blocks[0];
    assert!(playlists(&cx).is_empty() && !shows(&cx, block));
    // With room for it to the right.
    cx.simulate_resize(size(px(800.), px(450.)));

    run(&mut cx, "block.playlist.window.toggle", block).unwrap();
    let open = playlists(&cx);
    assert_eq!(open.len(), 1, "it opens");
    assert!(shows(&cx, block));
    let beside = window
        .update(&mut cx, |_, window, _| window.bounds())
        .unwrap();
    let playlist = open[0]
        .update(&mut cx, |_, window, _| window.bounds())
        .unwrap();
    assert!(
        playlist.left() >= beside.right() && playlist.top() == beside.top(),
        "beside the player window, not over it: {playlist:?} by {beside:?}"
    );
    let front = cx.update(|_, cx| cx.active_window());
    assert!(front == Some(window.into()), "keys stay with the video");

    run(&mut cx, "block.playlist.window.toggle", block).unwrap();
    assert!(playlists(&cx).is_empty(), "it closes");
    assert!(!shows(&cx, block));
}

#[gpui::test]
fn shows_one_a_block_and_closes_as_its_block_or_its_window_closes(cx: &mut TestAppContext) {
    let (mut cx, window, blocks) = playing(cx, &["clip.mp4", "clip-languages.mkv"]);
    run(&mut cx, "block.playlist.window.on", &blocks[0]).unwrap();
    let first = playlists(&cx)[0];
    run(&mut cx, "block.playlist.window.on", &blocks[0]).unwrap();
    assert!(playlists(&cx) == [first], "on again, the one open");
    let front = cx.update(|_, cx| cx.active_window());
    assert!(front == Some(first.into()), "comes to the front");
    run(&mut cx, "block.playlist.window.on", &blocks[1]).unwrap();
    let names: Vec<String> = blocks
        .iter()
        .map(|block| block.read_with(&cx, |block, _| block.id().to_string()))
        .collect();
    let mut seen = shown(&mut cx);
    seen.sort();
    let mut each = names.clone();
    each.sort();
    assert_eq!(seen, each, "each block its own");
    // Held here, a block would outlive its window.
    drop(blocks);

    run_named(&mut cx, "block.close", &names[0]).unwrap();
    assert_eq!(
        shown(&mut cx),
        [names[1].clone()],
        "the closed block's goes"
    );
    window
        .update(&mut cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert!(playlists(&cx).is_empty(), "and the rest with their window");
}

#[gpui::test]
fn closing_it_by_itself_leaves_its_block_with_none_and_says_so(cx: &mut TestAppContext) {
    let (mut cx, _, blocks) = playing(cx, &["clip.mp4"]);
    let block = &blocks[0];
    let mut listener = TestAppContext::update(&cx, |cx| events::listen(Scope::All, false, cx));
    let mut told = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        TestAppContext::update(cx, events::look);
        std::iter::from_fn(|| listener.try_recv().ok())
            .map(|event| event.kind)
            .filter(|kind| kind.starts_with("block.playlist.window"))
            .collect::<Vec<_>>()
    };

    run(&mut cx, "block.playlist.window.on", block).unwrap();
    assert_eq!(told(&mut cx), ["block.playlist.window.on"]);
    // ⌘W, with it in front.
    playlists(&cx)[0]
        .update(&mut cx, |_, window, _| window.activate_window())
        .unwrap();
    TestAppContext::update(&cx, |cx| api::run(Invocation::new("window.close"), cx)).unwrap();
    assert_eq!(
        told(&mut cx),
        ["block.playlist.window.off"],
        "closed by itself"
    );
    assert!(playlists(&cx).is_empty());
    assert!(!shows(&cx, block), "its block has none open");
    assert_eq!(
        cx.update(|_, cx| cx.windows().len()),
        1,
        "its player window stays"
    );

    run(&mut cx, "block.playlist.window.off", block).unwrap();
    assert_eq!(told(&mut cx), Vec::<&str>::new(), "closed already");
    run(&mut cx, "block.playlist.window.toggle", block).unwrap();
    assert_eq!(playlists(&cx).len(), 1, "and opens one again");
}

#[gpui::test]
fn turns_down_a_block_that_isnt_there(cx: &mut TestAppContext) {
    let (_, cx) = testing::start(cx);
    for command in [
        "block.playlist.window.toggle",
        "block.playlist.window.on",
        "block.playlist.window.off",
    ] {
        let missing = TestAppContext::update(&cx, |cx| {
            api::run(Invocation::new(command).on_block("nothing"), cx)
        });
        assert!(missing.is_err(), "{command}: no block of that name");
        let none = TestAppContext::update(&cx, |cx| api::run(Invocation::new(command), cx));
        assert!(
            none.is_err(),
            "{command}: an empty window has none in front"
        );
    }
    cx.run_until_parked();
    assert!(playlists(&cx).is_empty());
}

/// Whether the playlist window open asks for URLs.
fn asks_for_urls(cx: &mut VisualTestContext) -> bool {
    let open = playlists(cx);
    assert_eq!(open.len(), 1, "one open");
    open[0]
        .read_with(cx, |view, cx| view.asks_for_urls(cx))
        .unwrap()
}

#[gpui::test]
fn adding_urls_opens_it_in_front_asking_for_them(cx: &mut TestAppContext) {
    let (mut cx, _, blocks) = playing(cx, &["clip.mp4"]);
    let block = &blocks[0];
    run(&mut cx, "block.playlist.add_urls", block).unwrap();
    assert!(shows(&cx, block), "it opens");
    assert!(asks_for_urls(&mut cx));
    let front = cx.update(|_, cx| cx.active_window());
    assert!(
        front == Some(playlists(&cx)[0].into()),
        "in front, for the keys"
    );

    // Asked again, the one sheet up takes the keys.
    run(&mut cx, "block.playlist.add_urls", block).unwrap();
    assert_eq!(playlists(&cx).len(), 1);
    assert!(asks_for_urls(&mut cx));
}

#[gpui::test]
fn adding_urls_turns_down_a_block_that_isnt_there(cx: &mut TestAppContext) {
    let (_, cx) = testing::start(cx);
    let missing = TestAppContext::update(&cx, |cx| {
        api::run(
            Invocation::new("block.playlist.add_urls").on_block("nothing"),
            cx,
        )
    });
    assert!(missing.is_err());
    cx.run_until_parked();
    assert!(playlists(&cx).is_empty());
}
