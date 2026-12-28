use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use crate::api::{self, Invocation};
use crate::block::Block;
use crate::testing::{self, fixture, surround_sound};
use media::Effects;

fn effects(blocks: &[Entity<Block>], cx: &VisualTestContext) -> Vec<(bool, bool)> {
    blocks
        .iter()
        .map(|block| {
            let Effects {
                night_mode,
                dialogue_boost,
            } = block.read_with(cx, |view, _| view.effects());
            (night_mode, dialogue_boost)
        })
        .collect()
}

/// Night mode and the dialogue boost turn on and off for one block, for each
/// in a window, and for each everywhere: the boost where there's a center
/// channel.
#[gpui::test]
fn effects_turn_on_and_off_for_a_block_or_each(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let paths = vec![surround_sound(), fixture("tone.m4a")];
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    let blocks = |cx: &TestAppContext| {
        window
            .read_with(cx, |player_window, _| player_window.all_blocks())
            .unwrap()
    };
    testing::wait_until(&mut cx, |cx| {
        let blocks = blocks(cx);
        blocks.len() == 2
            && blocks
                .iter()
                .all(|block| block.read_with(cx, |view, _| view.player().is_known()))
    });
    let blocks = blocks(&cx);
    let surround = blocks[0].read_with(&cx, |view, _| view.id().to_string());
    let ask = |command: &str| {
        let invocation = Invocation::new(command);
        match command.starts_with("block.") {
            true => invocation.on_block(surround.clone()),
            false => invocation,
        }
    };
    let run = |command: &str| {
        TestAppContext::update(&cx, |cx| api::run(ask(command), cx)).unwrap();
        cx.run_until_parked();
        let states = ["night_mode", "dialogue_boost"].map(|effect| {
            let state = format!("block.audio.{effect}.toggle");
            let target = ask(&state).target;
            TestAppContext::update(&cx, |cx| api::state(&state, &target, cx)).unwrap()
        });
        let effects = effects(&blocks, &cx);
        let said = [effects[0].0, effects[0].1].map(Value::from);
        assert_eq!(states, said, "as the menus check it");
        effects
    };
    let (on, off) = (true, false);

    assert_eq!(
        run("block.audio.night_mode.toggle"),
        [(on, off), (off, off)]
    );
    assert_eq!(run("block.audio.night_mode.on"), [(on, off), (off, off)]);
    assert_eq!(run("block.audio.night_mode.off"), [(off, off), (off, off)]);
    assert_eq!(run("block.audio.night_mode.off"), [(off, off), (off, off)]);
    assert_eq!(
        run("block.audio.dialogue_boost.toggle"),
        [(off, on), (off, off)]
    );
    assert_eq!(
        run("block.audio.dialogue_boost.on"),
        [(off, on), (off, off)]
    );

    // Not on for all, so on for all; then on for all, so off for all.
    run("block.audio.night_mode.on");
    assert_eq!(run("window.audio.night_mode.toggle"), [(on, on), (on, off)]);
    assert_eq!(
        run("window.audio.night_mode.toggle"),
        [(off, on), (off, off)]
    );
    // On for each that has a center channel, so off.
    assert_eq!(
        run("window.audio.dialogue_boost.toggle"),
        [(off, off), (off, off)]
    );
    assert_eq!(run("app.audio.night_mode.on"), [(on, off), (on, off)]);
    assert_eq!(run("app.audio.dialogue_boost.on"), [(on, on), (on, off)]);
    assert_eq!(run("app.audio.dialogue_boost.off"), [(on, off), (on, off)]);
    assert_eq!(run("app.audio.night_mode.off"), [(off, off), (off, off)]);

    let inspected = TestAppContext::update(&cx, |cx| api::run(ask("block.inspect"), cx)).unwrap();
    assert_eq!(
        inspected["effects"],
        json!({"night_mode": false, "dialogue_boost": false})
    );
}
