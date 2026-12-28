use gpui::{Entity, TestAppContext, VisualTestContext, WindowHandle, px, size};
use serde_json::Value;

use super::*;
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

/// Run `command` on the block `name`.
fn run(cx: &mut VisualTestContext, command: &str, name: &str) -> Result<Value, Error> {
    let done = TestAppContext::update(cx, |cx| {
        api::run(Invocation::new(command).on_block(name), cx)
    });
    cx.run_until_parked();
    done
}

fn id(cx: &VisualTestContext, block: &Entity<Block>) -> String {
    block.read_with(cx, |block, _| block.id().to_string())
}

/// The equalizer windows open.
fn equalizers(cx: &VisualTestContext) -> Vec<WindowHandle<EqualizerWindowView>> {
    (cx.windows().into_iter())
        .filter_map(|window| window.downcast())
        .collect()
}

fn shows(cx: &VisualTestContext, block: &Entity<Block>) -> bool {
    block.read_with(cx, |block, _| block.shows_equalizer_window())
}

#[gpui::test]
fn each_block_has_one_beside_its_window(cx: &mut TestAppContext) {
    let (mut cx, window, blocks) = playing(cx, &["clip.mp4", "tone.m4a"]);
    let [one, other] = [&blocks[0], &blocks[1]].map(|block| id(&cx, block));
    // With room for it to the right.
    cx.simulate_resize(size(px(800.), px(450.)));
    run(&mut cx, "block.audio.equalizer.window.toggle", &one).unwrap();
    let first = equalizers(&cx)[0];
    let beside = (window.update(&mut cx, |_, window, _| window.bounds())).unwrap();
    let opened = (first.update(&mut cx, |_, window, _| window.bounds())).unwrap();
    assert!(opened.left() >= beside.right() && opened.top() == beside.top());
    assert_eq!(
        [&blocks[0], &blocks[1]].map(|block| shows(&cx, block)),
        [true, false]
    );

    // On again it comes to the front, and the other block gets its own.
    let front = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.active_window());
    assert!(front(&mut cx) != Some(first.into()));
    run(&mut cx, "block.audio.equalizer.window.on", &one).unwrap();
    assert!(equalizers(&cx) == [first] && front(&mut cx) == Some(first.into()));
    run(&mut cx, "block.audio.equalizer.window.on", &other).unwrap();
    assert_eq!(equalizers(&cx).len(), 2);

    for command in ["toggle", "off"] {
        let close = format!("block.audio.equalizer.window.{command}");
        run(&mut cx, &close, &one).unwrap();
        assert_eq!(equalizers(&cx).len(), 1, "off again does nothing");
    }
    assert_eq!(
        [&blocks[0], &blocks[1]].map(|block| shows(&cx, block)),
        [false, true]
    );
}

#[gpui::test]
fn it_moves_and_closes_with_its_block(cx: &mut TestAppContext) {
    let (mut cx, window, blocks) = playing(cx, &["clip.mp4", "tone.m4a"]);
    let names: Vec<String> = blocks.iter().map(|block| id(&cx, block)).collect();
    for name in &names {
        run(&mut cx, "block.audio.equalizer.window.on", name).unwrap();
    }
    // Held here, a block would outlive its window.
    drop(blocks);
    run(&mut cx, "block.move_to_new_window", &names[1]).unwrap();
    assert_eq!(equalizers(&cx).len(), 2);
    run(&mut cx, "block.close", &names[1]).unwrap();
    assert_eq!(equalizers(&cx).len(), 1);
    (window.update(&mut cx, |_, window, _| window.remove_window())).unwrap();
    cx.run_until_parked();
    assert!(equalizers(&cx).is_empty());
}

/// Closed with ⌘W, it's closed for its block too, and opens again.
#[gpui::test]
fn closed_by_itself_it_opens_again(cx: &mut TestAppContext) {
    let (mut cx, _, blocks) = playing(cx, &["clip.mp4"]);
    let name = id(&cx, &blocks[0]);
    run(&mut cx, "block.audio.equalizer.window.on", &name).unwrap();
    (equalizers(&cx)[0].update(&mut cx, |_, window, _| window.activate_window())).unwrap();
    TestAppContext::update(&cx, |cx| api::run(Invocation::new("window.close"), cx)).unwrap();
    cx.run_until_parked();
    assert!(equalizers(&cx).is_empty() && !shows(&cx, &blocks[0]));
    run(&mut cx, "block.audio.equalizer.window.toggle", &name).unwrap();
    assert!(equalizers(&cx).len() == 1 && shows(&cx, &blocks[0]));
}

#[gpui::test]
fn no_block_has_none(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    for command in ["toggle", "on"] {
        let command = format!("block.audio.equalizer.window.{command}");
        assert!(run(&mut cx, &command, "b99").is_err());
        let open = Invocation::new(&command);
        assert!(TestAppContext::update(&cx, |cx| api::run(open, cx)).is_err());
    }
    assert!(equalizers(&cx).is_empty());
}

/// ⌘E opens the window from its block and closes it from itself, and ⌥⌘E turns
/// the equalizer on and off from both. In the window they are for its block,
/// not for the one in front in the player's window.
#[gpui::test]
fn its_keys_work_in_the_player_and_in_the_window(cx: &mut TestAppContext) {
    let (mut cx, window, blocks) = playing(cx, &["clip.mp4", "tone.m4a"]);
    let on = |cx: &VisualTestContext| {
        [&blocks[0], &blocks[1]]
            .map(|block| block.read_with(cx, |block, _| block.effects().equalizer.on))
    };
    let focused = id(&cx, &blocks[1]);
    run(&mut cx, "block.focus", &focused).unwrap();
    testing::press(&mut cx, "secondary-alt-e");
    assert_eq!(on(&cx), [false, true]);
    testing::press(&mut cx, "secondary-e");
    cx.run_until_parked();
    let opened = equalizers(&cx)[0];

    // The keys go to the other block in the player's window.
    let other = id(&cx, &blocks[0]);
    run(&mut cx, "block.focus", &other).unwrap();
    let mut inside = VisualTestContext::from_window(opened.into(), &cx);
    inside.update(|window, _| window.activate_window());
    inside.run_until_parked();
    testing::press(&mut inside, "secondary-alt-e");
    assert_eq!(on(&cx), [false, false]);
    testing::press(&mut inside, "secondary-alt-e");
    assert_eq!(on(&cx), [false, true]);
    testing::press(&mut inside, "secondary-e");
    cx.run_until_parked();
    assert!(equalizers(&cx).is_empty());
    let open = window.read_with(&cx, |player_window, _| player_window.all_blocks().len());
    assert_eq!(open.unwrap(), 2, "the files stay");
}
