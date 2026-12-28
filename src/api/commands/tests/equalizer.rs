use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::*;
use crate::api::commands::audio::tests::playing;
use crate::api::{self, Invocation};
use crate::block::Block;
use crate::testing::{fixture, silent_clip};
use media::Equalizer;

fn run(command: &str, args: Value, cx: &VisualTestContext) -> Outcome {
    let done = TestAppContext::update(cx, |cx| {
        api::run(Invocation::new(command).with_args(args), cx)
    });
    cx.run_until_parked();
    done
}

fn equalizers(blocks: &[Entity<Block>], cx: &VisualTestContext) -> Vec<Equalizer> {
    (blocks.iter())
        .map(|block| block.read_with(cx, |view, _| view.effects().equalizer))
        .collect()
}

fn on(bands: Bands) -> Equalizer {
    Equalizer { on: true, bands }
}

#[test]
fn the_commands_name_each_band_by_its_frequency() {
    for (hertz, middle) in BAND_HERTZ.iter().zip(media::BAND_FREQUENCIES) {
        let named: f32 = hertz.parse().unwrap();
        assert!((middle - named).abs() < 1.0, "{hertz} is {middle}");
    }
}

/// A band and a preset are set for one block, for each in a window, and for
/// each everywhere, but for those without sound.
#[gpui::test]
fn bands_and_presets_are_set_for_a_block_or_each(cx: &mut TestAppContext) {
    let files = vec![silent_clip(), fixture("tune.flac"), fixture("tone.m4a")];
    let (blocks, cx) = playing(files, cx);
    let off = Equalizer::default();
    let last = blocks[2].read_with(&cx, |view, _| view.id().to_string());
    let ask = |command: &str, args: Value| {
        let asked = Invocation::new(command)
            .with_args(args)
            .on_block(last.clone());
        TestAppContext::update(&cx, |cx| api::run(asked, cx)).unwrap();
        cx.run_until_parked();
    };

    let set_band = json!({"band": "125", "gain": 4.5});
    ask("block.audio.equalizer.set_band", set_band.clone());
    let bass = on(Bands::FLAT.with_gain(2, 4.5));
    assert_eq!(equalizers(&blocks, &cx), [off, off, bass]);
    run("window.audio.equalizer.set_band", set_band, &cx).unwrap();
    assert_eq!(equalizers(&blocks, &cx), [off, bass, bass]);

    let rock = json!({"preset": "rock"});
    ask("block.audio.equalizer.set_preset", rock.clone());
    let preset = cx
        .read(|cx| equalizer::preset("Rock", &cx.global::<Settings>().equalizer_presets).unwrap());
    assert_eq!(equalizers(&blocks, &cx), [off, bass, on(preset.bands)]);
    run("app.audio.equalizer.set_preset", rock, &cx).unwrap();
    let rocks = on(preset.bands);
    assert_eq!(equalizers(&blocks, &cx), [off, rocks, rocks]);

    // The one without sound wasn't told: it would only say so.
    let said = blocks[0].read_with(&cx, |view, _| view.noted());
    assert_ne!(said.as_deref(), Some("No audio"));

    // Off for each keeps their bands.
    run("app.audio.equalizer.off", Value::Null, &cx).unwrap();
    let kept = Equalizer { on: false, ..rocks };
    assert_eq!(equalizers(&blocks, &cx), [off, kept, kept]);
    ask("block.audio.equalizer.on", Value::Null);
    assert_eq!(equalizers(&blocks, &cx), [off, kept, rocks]);
    // On for one of them, not for all: on for each, then off.
    run("window.audio.equalizer.toggle", Value::Null, &cx).unwrap();
    assert_eq!(equalizers(&blocks, &cx), [off, rocks, rocks]);
    run("window.audio.equalizer.toggle", Value::Null, &cx).unwrap();
    assert_eq!(equalizers(&blocks, &cx), [off, kept, kept]);
}

#[gpui::test]
fn what_no_band_or_preset_takes_is_refused(cx: &mut TestAppContext) {
    let (blocks, cx) = playing(vec![fixture("tone.m4a")], cx);
    for args in [
        json!({"band": "100", "gain": 3}),
        json!({"band": "125", "gain": 12.5}),
        json!({"band": "125", "gain": -13}),
        json!({"band": "125", "gain": "loud"}),
        json!({"band": "125"}),
        json!({"gain": 3}),
    ] {
        for command in [
            "block.audio.equalizer.set_band",
            "app.audio.equalizer.set_band",
        ] {
            assert!(run(command, args.clone(), &cx).is_err(), "{command} {args}");
        }
    }
    let no_such = json!({"preset": "Polka"});
    for command in [
        "block.audio.equalizer.set_preset",
        "window.audio.equalizer.set_preset",
        "app.equalizer.delete_preset",
    ] {
        let refused = run(command, no_such.clone(), &cx).unwrap_err();
        assert!(refused.is_not_found(), "{command}: {refused}");
    }
    assert_eq!(equalizers(&blocks, &cx), [Equalizer::default()]);
}

/// The bands are saved as a preset, which is then listed, picked and deleted
/// as the others are.
#[gpui::test]
fn the_users_presets_are_saved_and_deleted(cx: &mut TestAppContext) {
    let (blocks, cx) = playing(vec![fixture("tone.m4a")], cx);
    let set = |band: &str, gain: f64| {
        let args = json!({"band": band, "gain": gain});
        run("block.audio.equalizer.set_band", args, &cx).unwrap();
    };
    let save = |name: &str| {
        run(
            "block.audio.equalizer.save_preset",
            json!({"name": name}),
            &cx,
        )
    };
    let own = || -> Vec<(String, Value)> {
        let listed = run("app.equalizer.ls", Value::Null, &cx).unwrap();
        let listed = listed.as_array().unwrap().iter();
        listed
            .filter(|preset| preset["own"] == true)
            .map(|preset| {
                let name = preset["name"].as_str().unwrap();
                (name.to_owned(), preset["bands"][0].clone())
            })
            .collect()
    };
    let picked = || {
        let command = "block.audio.equalizer.set_preset";
        let target = Invocation::new(command).target;
        TestAppContext::update(&cx, |cx| api::state(command, &target, cx)).unwrap()
    };
    assert_eq!(picked(), json!("Flat"));
    set("31", 3.3);
    assert_eq!(picked(), Value::Null, "none has its bands");
    save(" Kitchen ").unwrap();
    assert_eq!(own(), [("Kitchen".to_owned(), json!(3.3))]);
    assert_eq!(picked(), json!("Kitchen"));

    // Another by its name, but for upper and lower case, takes its place.
    set("31", -2.0);
    save("KITCHEN").unwrap();
    assert_eq!(own(), [("KITCHEN".to_owned(), json!(-2.0))]);

    // Those that come with Plays stay, and so do their names.
    for name in ["Rock", "flat", "", "   "] {
        assert!(save(name).is_err(), "{name:?}");
    }
    let delete = |name: &str| run("app.equalizer.delete_preset", json!({"preset": name}), &cx);
    let refused = delete("Rock").unwrap_err().to_string();
    assert_eq!(refused, "“Rock” comes with Plays, so it stays");

    // Deleted, new files have none, and the file keeps its bands.
    let starts_with = |name: Option<&str>| {
        let args = json!({"key": "equalizer", "value": name});
        run("app.settings.set", args, &cx).unwrap();
    };
    let new_files = || cx.read(|cx| cx.global::<Settings>().equalizer.clone());
    starts_with(Some("kitchen"));
    assert_eq!(new_files().as_deref(), Some("KITCHEN"));
    delete("kitchen").unwrap();
    assert_eq!((own(), new_files()), (Vec::new(), None));
    let bass = on(Bands::FLAT.with_gain(0, -2.0));
    assert_eq!(equalizers(&blocks, &cx), [bass]);

    // One that new files don't have leaves them theirs.
    save("Attic").unwrap();
    starts_with(Some("Jazz"));
    delete("Attic").unwrap();
    assert_eq!(new_files().as_deref(), Some("Jazz"));
}
