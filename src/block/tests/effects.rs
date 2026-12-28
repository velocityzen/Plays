use std::path::PathBuf;

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::*;
use crate::block::osd::Osd;
use crate::testing::{self, fixture, surround_sound};
use media::testing::made::media;

const NONE: Effects = Effects {
    night_mode: false,
    dialogue_boost: false,
    same_loudness: false,
};
const NIGHT: Effects = Effects {
    night_mode: true,
    ..NONE
};
const DIALOGUE: Effects = Effects {
    dialogue_boost: true,
    ..NONE
};

/// A block playing `file`, once it's known.
pub(in crate::block::block) fn playing(
    file: PathBuf,
    cx: &mut TestAppContext,
) -> (Entity<Block>, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![file], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, _| {
                !player_window.all_blocks().is_empty()
            })
            .unwrap()
    });
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    known(&block, &mut cx);
    (block, cx)
}

fn known(block: &Entity<Block>, cx: &mut VisualTestContext) {
    testing::wait_until(cx, |cx| {
        block.read_with(cx, |view, _| view.player().is_known())
    });
}

/// Play `file` in `block`'s place, once it's known.
pub(in crate::block::block) fn play(
    block: &Entity<Block>,
    file: PathBuf,
    cx: &mut VisualTestContext,
) {
    block.update(cx, |view, cx| view.play_instead(file, cx));
    known(block, cx);
}

/// The effects `block` has on, and what it last said.
fn effects(block: &Entity<Block>, cx: &VisualTestContext) -> (Effects, Option<String>) {
    block.read_with(cx, |view, _| {
        let said = view.osd().and_then(|(osd, _)| match osd {
            Osd::Text(text) => Some(text.to_string()),
            _ => None,
        });
        (view.effects(), said)
    })
}

fn said(text: &str) -> Option<String> {
    Some(text.to_owned())
}

#[gpui::test]
fn night_mode_turns_on_and_off_saying_so(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(fixture("tone.m4a"), cx);
    assert_eq!(effects(&block, &cx), (NONE, None));
    block.update(&mut cx, |view, cx| view.turn_night_mode(|on| !on, cx));
    assert_eq!(effects(&block, &cx), (NIGHT, said("Night mode on")));
    block.update(&mut cx, |view, cx| view.turn_night_mode(|_| true, cx));
    assert_eq!(effects(&block, &cx).0, NIGHT, "on already");
    block.update(&mut cx, |view, cx| view.turn_night_mode(|on| !on, cx));
    assert_eq!(effects(&block, &cx), (NONE, said("Night mode off")));
}

#[gpui::test]
fn the_same_loudness_turns_on_and_off_saying_so(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(fixture("tone.m4a"), cx);
    let same = Effects {
        same_loudness: true,
        ..NONE
    };
    block.update(&mut cx, |view, cx| view.turn_same_loudness(|on| !on, cx));
    assert_eq!(effects(&block, &cx), (same, said("Same loudness on")));
    block.update(&mut cx, |view, cx| view.turn_same_loudness(|on| !on, cx));
    assert_eq!(effects(&block, &cx), (NONE, said("Same loudness off")));
}

#[gpui::test]
fn a_dialogue_boost_is_for_sound_with_a_center_channel(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(surround_sound(), cx);
    block.update(&mut cx, |view, cx| view.turn_dialogue_boost(|on| !on, cx));
    assert_eq!(effects(&block, &cx), (DIALOGUE, said("Dialogue boost on")));
    // It stays on for the files after this one, and turns off in them, but
    // not on again: a stereo file has nothing to boost.
    play(&block, fixture("western-tags.wav"), &mut cx);
    assert_eq!(effects(&block, &cx).0, DIALOGUE);
    block.update(&mut cx, |view, cx| view.turn_dialogue_boost(|on| !on, cx));
    assert_eq!(effects(&block, &cx), (NONE, said("Dialogue boost off")));
    block.update(&mut cx, |view, cx| view.turn_dialogue_boost(|on| !on, cx));
    assert_eq!(effects(&block, &cx), (NONE, said("No center channel")));
}

#[gpui::test]
fn a_file_with_no_sound_has_no_effects_to_turn_on(cx: &mut TestAppContext) {
    let clip = fixture("clip.mp4");
    let silent = media(
        "clip-silent.mp4",
        &["-i", clip.to_str().unwrap(), "-an", "-c", "copy"],
    );
    let (block, mut cx) = playing(silent, cx);
    block.update(&mut cx, |view, cx| view.turn_night_mode(|on| !on, cx));
    assert_eq!(effects(&block, &cx), (NONE, said("No audio")));
    block.update(&mut cx, |view, cx| view.turn_dialogue_boost(|on| !on, cx));
    assert_eq!(effects(&block, &cx), (NONE, said("No audio")));
    block.update(&mut cx, |view, cx| view.turn_same_loudness(|on| !on, cx));
    assert_eq!(effects(&block, &cx), (NONE, said("No audio")));
}

/// A file has the effects it had last, and those of the one before it.
#[gpui::test]
fn each_file_keeps_its_effects(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(surround_sound(), cx);
    block.update(&mut cx, |view, cx| view.turn_dialogue_boost(|_| true, cx));
    play(&block, fixture("tone.m4a"), &mut cx);
    block.update(&mut cx, |view, cx| {
        view.turn_dialogue_boost(|_| false, cx);
        view.turn_night_mode(|_| true, cx);
    });
    let both = Effects {
        night_mode: true,
        ..DIALOGUE
    };
    play(&block, surround_sound(), &mut cx);
    assert_eq!(effects(&block, &cx).0, both, "its own, and the last one's");
    block.update(&mut cx, |view, cx| {
        view.turn_dialogue_boost(|_| false, cx);
        view.turn_night_mode(|_| false, cx);
    });
    play(&block, fixture("tone.m4a"), &mut cx);
    assert_eq!(effects(&block, &cx).0, NIGHT);
}

/// Opened again in a block of its own, a file has the effects it had, unless
/// Settings say to start each one anew.
#[gpui::test]
fn a_file_opened_again_has_its_effects_if_settings_say_so(cx: &mut TestAppContext) {
    use crate::settings::{Save, Settings};

    let (block, mut cx) = playing(fixture("tone.m4a"), cx);
    block.update(&mut cx, |view, cx| view.turn_night_mode(|_| true, cx));
    let note = block.read_with(&cx, |view, cx| view.progress(cx));
    let again = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let source = Source::File(fixture("tone.m4a"));
            Block::new(source, Vec::new(), false, None, cx).effects()
        })
    };
    cx.update(|_, cx| crate::progress::note(note, true, cx));
    assert_eq!(again(&mut cx), NIGHT);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.resume_files = false;
            s.resume_in_playlists = false;
        })
    });
    assert_eq!(again(&mut cx), NONE);
}
