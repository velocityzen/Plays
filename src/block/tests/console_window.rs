use gpui::{Entity, TestAppContext, VisualTestContext, WindowHandle, px, size};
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
    let started = testing::wait_until(&mut cx, |cx| testing::all_started(window, files.len(), cx));
    assert!(started, "they open");
    let blocks = window
        .read_with(&cx, |player_window, _| player_window.players())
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

/// The console windows open.
fn consoles(cx: &VisualTestContext) -> Vec<WindowHandle<ConsoleWindowView>> {
    cx.windows()
        .into_iter()
        .filter_map(|window| window.downcast::<ConsoleWindowView>())
        .collect()
}

/// Whether `block` says its console window is open.
fn shows(cx: &VisualTestContext, block: &Entity<Block>) -> bool {
    block.read_with(cx, |block, _| block.shows_console_window())
}

/// The block each console window shows, by its id.
fn shown(cx: &mut VisualTestContext) -> Vec<String> {
    consoles(cx)
        .into_iter()
        .map(|console| {
            console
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
    assert!(consoles(&cx).is_empty() && !shows(&cx, block));
    // With room for it to the right.
    cx.simulate_resize(size(px(800.), px(450.)));

    run(&mut cx, "block.console.window.toggle", block).unwrap();
    let open = consoles(&cx);
    assert_eq!(open.len(), 1, "it opens");
    assert!(shows(&cx, block));
    let beside = window
        .update(&mut cx, |_, window, _| window.bounds())
        .unwrap();
    let console = open[0]
        .update(&mut cx, |_, window, _| window.bounds())
        .unwrap();
    assert!(
        console.left() >= beside.right() && console.top() == beside.top(),
        "beside the player window, not over it: {console:?} by {beside:?}"
    );

    run(&mut cx, "block.console.window.toggle", block).unwrap();
    assert!(consoles(&cx).is_empty(), "it closes");
    assert!(!shows(&cx, block));

    // With no room on either side, in the middle of the screen.
    let screen = cx.update(|window, cx| window.display(cx).unwrap().bounds());
    cx.simulate_resize(size(screen.size.width - px(200.), px(450.)));
    run(&mut cx, "block.console.window.toggle", block).unwrap();
    let console = consoles(&cx)[0]
        .update(&mut cx, |_, window, _| window.bounds())
        .unwrap();
    assert_eq!(console.center().x, screen.center().x, "{console:?}");
}

#[gpui::test]
fn shows_one_a_block_and_opens_again_as_it_was(cx: &mut TestAppContext) {
    let (mut cx, _, blocks) = playing(cx, &["clip.mp4", "clip-languages.mkv"]);
    run(&mut cx, "block.console.window.on", &blocks[0]).unwrap();
    let first = consoles(&cx)[0];
    let front = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.active_window());
    assert!(front(&mut cx) != Some(first.into()));
    run(&mut cx, "block.console.window.on", &blocks[0]).unwrap();
    assert!(consoles(&cx) == [first], "on again, the one open");
    assert!(front(&mut cx) == Some(first.into()), "comes to the front");
    run(&mut cx, "block.console.window.on", &blocks[1]).unwrap();
    let names: Vec<String> = blocks
        .iter()
        .map(|block| block.read_with(&cx, |block, _| block.id().to_string()))
        .collect();
    let mut seen = shown(&mut cx);
    seen.sort();
    let mut each = names.clone();
    each.sort();
    assert_eq!(seen, each, "each block its own");

    // Closed as the command is done.
    TestAppContext::update(&cx, |cx| {
        let off = Invocation::new("block.console.window.off").on_block(&names[0]);
        api::run(off, cx).unwrap();
    });
    assert!(!shows(&cx, &blocks[0]));
    cx.run_until_parked();
    assert_eq!(shown(&mut cx), [names[1].clone()]);
    run(&mut cx, "block.console.window.off", &blocks[0]).unwrap();
    assert_eq!(shown(&mut cx), [names[1].clone()], "off again does nothing");
    assert!(!shows(&cx, &blocks[0]) && shows(&cx, &blocks[1]));
}

#[gpui::test]
fn closes_as_its_block_or_its_window_closes(cx: &mut TestAppContext) {
    let (mut cx, window, blocks) = playing(cx, &["clip.mp4", "clip-languages.mkv"]);
    for block in &blocks {
        run(&mut cx, "block.console.window.on", block).unwrap();
    }
    assert_eq!(consoles(&cx).len(), 2);
    let names: Vec<String> = blocks
        .iter()
        .map(|block| block.read_with(&cx, |block, _| block.id().to_string()))
        .collect();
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
    assert!(consoles(&cx).is_empty(), "and the rest with their window");
}

#[gpui::test]
fn stays_with_its_block_as_it_moves(cx: &mut TestAppContext) {
    let (mut cx, window, blocks) = playing(cx, &["clip.mp4", "clip-languages.mkv"]);
    run(&mut cx, "block.console.window.on", &blocks[1]).unwrap();
    run(&mut cx, "block.move_to_new_window", &blocks[1]).unwrap();
    let still = window
        .read_with(&cx, |player_window, _| player_window.players().len())
        .unwrap();
    assert_eq!(still, 1, "the block moved");
    let name = blocks[1].read_with(&cx, |block, _| block.id().to_string());
    assert_eq!(shown(&mut cx), [name], "its console stays open, showing it");
    assert!(shows(&cx, &blocks[1]));
}

#[gpui::test]
fn closing_it_by_itself_leaves_its_block_with_none(cx: &mut TestAppContext) {
    let (mut cx, _, blocks) = playing(cx, &["clip.mp4"]);
    let block = &blocks[0];
    run(&mut cx, "block.console.window.on", block).unwrap();
    // ⌘W, with it in front.
    consoles(&cx)[0]
        .update(&mut cx, |_, window, _| window.activate_window())
        .unwrap();
    TestAppContext::update(&cx, |cx| api::run(Invocation::new("window.close"), cx)).unwrap();
    cx.run_until_parked();
    assert!(consoles(&cx).is_empty());
    assert!(!shows(&cx, block), "its block has none open");
    assert_eq!(
        cx.update(|_, cx| cx.windows().len()),
        1,
        "its player window stays"
    );

    run(&mut cx, "block.console.window.toggle", block).unwrap();
    assert_eq!(consoles(&cx).len(), 1, "and opens one again");
}

#[gpui::test]
fn turns_down_a_block_that_isnt_there(cx: &mut TestAppContext) {
    let (_, cx) = testing::start(cx);
    for command in [
        "block.console.window.toggle",
        "block.console.window.on",
        "block.console.window.off",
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
    assert!(consoles(&cx).is_empty());
}

#[gpui::test]
fn tells_it_opened_and_closed_however_it_closes(cx: &mut TestAppContext) {
    let (mut cx, _, blocks) = playing(cx, &["clip.mp4"]);
    let block = &blocks[0];
    let mut listener = TestAppContext::update(&cx, |cx| events::listen(Scope::All, false, cx));
    let mut told = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        TestAppContext::update(cx, events::look);
        std::iter::from_fn(|| listener.try_recv().ok())
            .map(|event| event.kind)
            .filter(|kind| kind.starts_with("block.console"))
            .collect::<Vec<_>>()
    };

    run(&mut cx, "block.console.window.on", block).unwrap();
    assert_eq!(told(&mut cx), ["block.console.window.on"]);
    run(&mut cx, "block.console.window.on", block).unwrap();
    assert_eq!(told(&mut cx), Vec::<&str>::new(), "open already");

    consoles(&cx)[0]
        .update(&mut cx, |_, window, _| window.remove_window())
        .unwrap();
    assert_eq!(
        told(&mut cx),
        ["block.console.window.off"],
        "closed by itself"
    );

    run(&mut cx, "block.console.window.toggle", block).unwrap();
    run(&mut cx, "block.console.window.off", block).unwrap();
    assert_eq!(
        told(&mut cx),
        ["block.console.window.on", "block.console.window.off"],
        "and as turned, the overlay none of it"
    );
}
