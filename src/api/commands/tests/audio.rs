use std::path::PathBuf;

use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use crate::api::{self, Invocation};
use crate::block::Block;
use crate::testing::{self, fixture, silent_clip, surround_sound};
use media::Effects;

fn effects(blocks: &[Entity<Block>], cx: &VisualTestContext) -> Vec<(bool, bool)> {
    blocks
        .iter()
        .map(|block| {
            let effects: Effects = block.read_with(cx, |view, _| view.effects());
            (effects.night_mode, effects.dialogue_boost)
        })
        .collect()
}

/// Blocks playing `paths` in a window, once each file is known.
pub(in crate::api::commands) fn playing(
    paths: Vec<PathBuf>,
    cx: &mut TestAppContext,
) -> (Vec<Entity<Block>>, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    let count = paths.len();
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
        blocks.len() == count
            && blocks
                .iter()
                .all(|block| block.read_with(cx, |view, _| view.player().is_known()))
    });
    (blocks(&cx), cx)
}

/// Night mode and the dialogue boost turn on and off for one block, for each
/// in a window, and for each everywhere: the boost where there's a center
/// channel.
#[gpui::test]
fn effects_turn_on_and_off_for_a_block_or_each(cx: &mut TestAppContext) {
    let (blocks, cx) = playing(vec![surround_sound(), fixture("tone.m4a")], cx);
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
        json!({
            "night_mode": false,
            "dialogue_boost": false,
            "same_loudness": false,
            "equalizer": {"on": false, "bands": media::Bands::FLAT},
            "skip_silence": false,
        })
    );
}

/// Whether an effect is one of these.
type IsOn = fn(Effects) -> bool;

/// A block that has nothing to change isn't told to: it would only say so.
#[gpui::test]
fn effects_for_each_pass_over_blocks_they_dont_change(cx: &mut TestAppContext) {
    let (blocks, cx) = playing(
        vec![surround_sound(), fixture("tone.m4a"), silent_clip()],
        cx,
    );
    // What each block says of it, and whether the effect is on in it.
    let run = |command: &str, is_on: IsOn| {
        TestAppContext::update(&cx, |cx| {
            for block in &blocks {
                block.update(cx, |view, cx| view.note("Nothing", cx));
            }
            api::run(Invocation::new(command), cx)
        })
        .unwrap();
        cx.run_until_parked();
        blocks
            .iter()
            .map(|block| {
                block.read_with(&cx, |view, _| {
                    (view.noted().unwrap(), is_on(view.effects()))
                })
            })
            .collect::<Vec<_>>()
    };
    let says = |text: &str, on| (text.to_owned(), on);
    let nothing = says("Nothing", false);

    let boost = |effects: Effects| effects.dialogue_boost;
    assert_eq!(
        run("window.audio.dialogue_boost.toggle", boost),
        [
            says("Dialogue Boost On", true),
            nothing.clone(),
            nothing.clone()
        ]
    );
    assert_eq!(
        run("window.audio.dialogue_boost.toggle", boost),
        [
            says("Dialogue Boost Off", false),
            nothing.clone(),
            nothing.clone()
        ]
    );
    let ways: [(&str, &str, IsOn); 4] = [
        ("skip_silence", "Skip Silence", |effects| {
            effects.skip_silence
        }),
        ("equalizer", "Equalizer", |effects| effects.equalizer.on),
        ("night_mode", "Night Mode", |effects| effects.night_mode),
        ("same_loudness", "Same Loudness", |effects| {
            effects.same_loudness
        }),
    ];
    for (command, name, is_on) in ways {
        for (state, on) in [("On", true), ("Off", false)] {
            let said = says(&format!("{name} {state}"), on);
            assert_eq!(
                run(&format!("window.audio.{command}.toggle"), is_on),
                [said.clone(), said, nothing.clone()],
                "{command}: one without sound doesn't count"
            );
        }
    }
}

#[gpui::test]
fn the_same_loudness_turns_on_and_off_for_a_block_or_each(cx: &mut TestAppContext) {
    turns_on_and_off_for_a_block_or_each("same_loudness", |effects| effects.same_loudness, cx);
}

#[gpui::test]
fn skip_silence_turns_on_and_off_for_a_block_or_each(cx: &mut TestAppContext) {
    turns_on_and_off_for_a_block_or_each("skip_silence", |effects| effects.skip_silence, cx);
}

/// `effect` turns on and off for one block, for each in a window, and for each
/// everywhere.
fn turns_on_and_off_for_a_block_or_each(effect: &str, is_on: IsOn, cx: &mut TestAppContext) {
    let (blocks, cx) = playing(vec![fixture("tone.m4a"), fixture("tune.flac")], cx);
    let first = blocks[0].read_with(&cx, |view, _| view.id().to_string());
    let run = |command: &str| {
        let ask = |command: &str| match command.starts_with("block.") {
            true => Invocation::new(command).on_block(first.clone()),
            false => Invocation::new(command),
        };
        TestAppContext::update(&cx, |cx| api::run(ask(command), cx)).unwrap();
        cx.run_until_parked();
        let on = |block: &Entity<Block>| block.read_with(&cx, |view, _| is_on(view.effects()));
        let toggle = format!("block.audio.{effect}.toggle");
        let target = ask(&toggle).target;
        let state = TestAppContext::update(&cx, |cx| api::state(&toggle, &target, cx));
        assert_eq!(state.unwrap(), Value::from(on(&blocks[0])));
        [on(&blocks[0]), on(&blocks[1])]
    };
    for (scope, way, is) in [
        ("block", "toggle", [true, false]),
        ("block", "on", [true, false]),
        ("window", "toggle", [true, true]),
        ("window", "toggle", [false, false]),
        ("app", "on", [true, true]),
        ("block", "off", [false, true]),
        ("window", "off", [false, false]),
        ("window", "on", [true, true]),
        ("app", "off", [false, false]),
    ] {
        let command = format!("{scope}.audio.{effect}.{way}");
        assert_eq!(run(&command), is, "{command}");
    }
}
