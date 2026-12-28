use std::path::PathBuf;

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::*;
use crate::block::block::loudness::tests::tone;
use crate::block::osd::Osd;
use crate::settings::Save;
use crate::testing::{self, fixture, silent_clip, surround_sound};
use media::testing::{http, stream_media};

const NONE: Effects = Effects {
    night_mode: false,
    dialogue_boost: false,
    same_loudness: false,
    equalizer: Equalizer {
        on: false,
        bands: Bands::FLAT,
    },
    skip_silence: false,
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
    playing_source(Source::File(file), cx)
}

/// A block playing `source`, once it's known.
fn playing_source(source: Source, cx: &mut TestAppContext) -> (Entity<Block>, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_sources(vec![source], cx)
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
fn skip_silence_turns_on_and_off_saying_so(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(fixture("tone.m4a"), cx);
    let skips = Effects {
        skip_silence: true,
        ..NONE
    };
    block.update(&mut cx, |view, cx| view.turn_skip_silence(|on| !on, cx));
    assert_eq!(effects(&block, &cx), (skips, said("Skip silence on")));
    // The next file goes on with it, and one without sound still turns it off.
    play(&block, silent_clip(), &mut cx);
    assert_eq!(effects(&block, &cx).0, skips);
    block.update(&mut cx, |view, cx| view.turn_skip_silence(|on| !on, cx));
    assert_eq!(effects(&block, &cx), (NONE, said("Skip silence off")));
}

/// A live stream comes no faster than it plays, so nothing of it is skipped.
#[gpui::test]
fn a_live_stream_skips_no_silence(cx: &mut TestAppContext) {
    let stream = http::serve_live(stream_media().join("stream.ts"), 4.0);
    let live = Source::parse_url(&format!("http://{stream}/live.ts")).unwrap();
    let (block, mut cx) = playing_source(live, cx);
    assert!(block.read_with(&cx, |view, _| view.player().is_live()));
    block.update(&mut cx, |view, cx| view.turn_skip_silence(|on| !on, cx));
    let refused = said("A live stream can't skip silence");
    assert_eq!(effects(&block, &cx), (NONE, refused));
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
    let (block, mut cx) = playing(silent_clip(), cx);
    block.update(&mut cx, |view, cx| view.turn_night_mode(|on| !on, cx));
    assert_eq!(effects(&block, &cx), (NONE, said("No audio")));
    block.update(&mut cx, |view, cx| view.turn_dialogue_boost(|on| !on, cx));
    assert_eq!(effects(&block, &cx), (NONE, said("No audio")));
    block.update(&mut cx, |view, cx| view.turn_same_loudness(|on| !on, cx));
    assert_eq!(effects(&block, &cx), (NONE, said("No audio")));
    block.update(&mut cx, |view, cx| view.turn_skip_silence(|on| !on, cx));
    assert_eq!(effects(&block, &cx), (NONE, said("No audio")));
    block.update(&mut cx, |view, cx| view.turn_equalizer(|on| !on, cx));
    assert_eq!(effects(&block, &cx), (NONE, said("No audio")));
    block.update(&mut cx, |view, cx| view.set_equalizer_band(0, 3.0, cx));
    assert_eq!(effects(&block, &cx), (NONE, said("No audio")));
    let rock = cx.update(|_, cx| equalizer::preset("Rock", OwnPresets::of(cx)).unwrap());
    block.update(&mut cx, |view, cx| view.set_equalizer_preset(&rock, cx));
    assert_eq!(effects(&block, &cx), (NONE, said("No audio")));
}

fn equalized(on: bool, bands: Bands) -> Effects {
    Effects {
        equalizer: Equalizer { on, bands },
        ..NONE
    }
}

/// A band or a preset turns the equalizer on. Off, it keeps its bands.
#[gpui::test]
fn the_equalizer_is_set_saying_so(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(fixture("tone.m4a"), cx);
    let band = Bands::FLAT.with_gain(5, 3.5);
    block.update(&mut cx, |view, cx| view.set_equalizer_band(5, 3.52, cx));
    let set = (equalized(true, band), said("1 kHz: +3.5 dB"));
    assert_eq!(effects(&block, &cx), set);
    block.update(&mut cx, |view, cx| view.turn_equalizer(|on| !on, cx));
    let off = (equalized(false, band), said("Equalizer off"));
    assert_eq!(effects(&block, &cx), off);
    block.update(&mut cx, |view, cx| view.turn_equalizer(|on| !on, cx));
    let on = (equalized(true, band), said("Equalizer on"));
    assert_eq!(effects(&block, &cx), on);

    // The other bands stay, and no gain goes past the most there is.
    block.update(&mut cx, |view, cx| view.turn_equalizer(|_| false, cx));
    block.update(&mut cx, |view, cx| view.set_equalizer_band(9, -40.0, cx));
    let both = band.with_gain(9, -12.0);
    let set = (equalized(true, both), said("16 kHz: −12 dB"));
    assert_eq!(effects(&block, &cx), set);

    let rock = cx.update(|_, cx| equalizer::preset("Rock", OwnPresets::of(cx)).unwrap());
    block.update(&mut cx, |view, cx| view.set_equalizer_preset(&rock, cx));
    let set = (equalized(true, rock.bands), said("Equalizer: Rock"));
    assert_eq!(effects(&block, &cx), set);
}

fn set_in_settings(on: bool, bands: Bands, cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.equalizer = Equalizer { on, bands });
    });
    cx.run_until_parked();
}

/// Each change of the equalizer in Settings is heard by an open block at once,
/// without a note, until the block has one of its own.
#[gpui::test]
fn a_block_has_the_equalizer_in_settings_until_it_has_its_own(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(fixture("tone.m4a"), cx);
    let bass = Bands::FLAT.with_gain(0, 6.0);
    for (on, bands) in [(true, bass), (true, bass.with_gain(0, 7.0)), (false, bass)] {
        set_in_settings(on, bands, &mut cx);
        assert_eq!(effects(&block, &cx), (equalized(on, bands), None));
    }

    // Set for the block, from the bands it had, it's the block's own.
    set_in_settings(true, bass, &mut cx);
    block.update(&mut cx, |view, cx| view.set_equalizer_band(1, 3.0, cx));
    let own = bass.with_gain(1, 3.0);
    assert_eq!(effects(&block, &cx).0, equalized(true, own));
    for on in [false, true] {
        set_in_settings(on, Bands::FLAT.with_gain(9, 4.0), &mut cx);
        assert_eq!(effects(&block, &cx).0, equalized(true, own), "not both");
    }

    // Off for the block, that in Settings isn't on in its place.
    block.update(&mut cx, |view, cx| view.turn_equalizer(|on| !on, cx));
    assert_eq!(effects(&block, &cx).0, equalized(false, own));
    set_in_settings(true, bass, &mut cx);
    assert_eq!(effects(&block, &cx).0, equalized(false, own));

    block.update(&mut cx, |view, cx| view.use_settings_equalizer(cx));
    let follows = (equalized(true, bass), said("Equalizer as in Settings"));
    assert_eq!(effects(&block, &cx), follows);
    set_in_settings(true, own, &mut cx);
    assert_eq!(effects(&block, &cx).0, equalized(true, own));
}

/// Back in a file with an equalizer of its own, the block has that, and
/// Settings no longer change it.
#[gpui::test]
fn a_block_that_goes_back_to_a_file_has_the_equalizer_of_that_file(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(fixture("tone.m4a"), cx);
    let [own, bass, treble] = [5, 0, 9].map(|band| Bands::FLAT.with_gain(band, 6.0));
    block.update(&mut cx, |view, cx| view.set_equalizer_band(5, 6.0, cx));
    play(&block, fixture("western-tags.wav"), &mut cx);
    set_in_settings(true, bass, &mut cx);
    block.update(&mut cx, |view, cx| view.use_settings_equalizer(cx));
    assert_eq!(effects(&block, &cx).0, equalized(true, bass));

    play(&block, fixture("tone.m4a"), &mut cx);
    assert_eq!(effects(&block, &cx).0, equalized(true, own));
    set_in_settings(true, treble, &mut cx);
    assert_eq!(effects(&block, &cx).0, equalized(true, own));
    let kept = block.read_with(&cx, |view, cx| view.progress(cx).unwrap().kept.equalizer);
    assert_eq!(kept, BlockEqualizer::On { bands: own });
}

/// Without sound there is no equalizer to have, of its own or of Settings.
#[gpui::test]
fn a_file_with_no_sound_says_so_when_told_to_use_settings(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(silent_clip(), cx);
    block.update(&mut cx, |view, cx| view.use_settings_equalizer(cx));
    assert_eq!(effects(&block, &cx), (NONE, said("No audio")));
}

/// A new block has the equalizer in Settings, and a file with one of its own
/// keeps that.
#[gpui::test]
fn new_blocks_have_the_equalizer_that_settings_say(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(fixture("tone.m4a"), cx);
    let opened = |on: bool, bands: Bands, cx: &mut VisualTestContext| {
        set_in_settings(on, bands, cx);
        cx.update(|_, cx| {
            let source = Source::File(fixture("tone.m4a"));
            Block::new(source, Vec::new(), false, None, cx).effects()
        })
    };
    let bass = Bands::FLAT.with_gain(0, 6.0);
    assert_eq!(opened(true, bass, &mut cx), equalized(true, bass));
    // Off, its bands are there once it's turned on.
    assert_eq!(opened(false, bass, &mut cx), equalized(false, bass));
    assert_eq!(opened(false, Bands::FLAT, &mut cx), NONE);

    let kept = |cx: &VisualTestContext| {
        block.read_with(cx, |view, cx| {
            let kept = view.progress(cx).unwrap().kept;
            (kept.effects, kept.equalizer)
        })
    };
    set_in_settings(true, bass, &mut cx);
    let nothing = (None, BlockEqualizer::default());
    assert_eq!(kept(&cx), nothing, "that of Settings isn't the file's");
    let other = Bands::FLAT.with_gain(1, 6.0);
    set_in_settings(false, Bands::FLAT, &mut cx);
    block.update(&mut cx, |view, cx| view.set_equalizer_band(1, 6.0, cx));
    assert_eq!(kept(&cx), (None, BlockEqualizer::On { bands: other }));
    let note = block.read_with(&cx, |view, cx| view.progress(cx));
    cx.update(|_, cx| crate::progress::note(note, true, cx));
    assert_eq!(opened(true, bass, &mut cx), equalized(true, other));

    // The file after it in the block takes it over, until it's the one in
    // Settings again.
    play(&block, fixture("western-tags.wav"), &mut cx);
    assert_eq!(effects(&block, &cx).0, equalized(true, other));
    block.update(&mut cx, |view, cx| view.use_settings_equalizer(cx));
    assert_eq!(effects(&block, &cx).0, equalized(true, bass));
    assert_eq!(kept(&cx), nothing);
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

/// An effect that is on changes nothing in a sound that has nothing for it: no
/// center channel, no flat equalizer, no loudness that is right already.
/// Skip silence changes the time, not the sound.
#[gpui::test]
fn an_effect_changes_the_sound_only_where_it_does_something(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(fixture("tone.m4a"), cx);
    let changes = |effects: Effects, cx: &mut VisualTestContext| {
        block.update(cx, |view, cx| {
            view.set_effects(effects, cx);
            view.changes_sound()
        })
    };
    let equalizer = |on, bands| Effects {
        equalizer: Equalizer { on, bands },
        ..NONE
    };
    let bass = Bands::FLAT.with_gain(0, 6.0);
    let same_loudness = Effects {
        same_loudness: true,
        ..NONE
    };
    let skip_silence = Effects {
        skip_silence: true,
        ..NONE
    };
    for (effects, there) in [
        (NONE, false),
        (NIGHT, true),
        (DIALOGUE, false),
        (skip_silence, false),
        (equalizer(true, bass), true),
        (equalizer(true, Bands::FLAT), false),
        (equalizer(false, bass), false),
    ] {
        assert_eq!(changes(effects, &mut cx), there, "{effects:?}");
    }

    play(&block, surround_sound(), &mut cx);
    assert!(changes(DIALOGUE, &mut cx), "a center channel");
    for (gain, there) in [("0.00", false), ("-6.00", true)] {
        let tag = format!("REPLAYGAIN_TRACK_GAIN={gain} dB");
        let name = format!("effects-gain{gain}.flac");
        play(&block, tone(&name, 20.0, &[&tag]), &mut cx);
        assert_eq!(changes(same_loudness, &mut cx), there, "{gain} dB");
    }
}
