use std::os::unix::fs::PermissionsExt;

use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::*;
use crate::api::commands::audio::tests::playing;
use crate::api::{self, Invocation};
use crate::block::Block;
use crate::files::{Folder, permissions_hold_here, test_folder};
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
    let preset = cx.read(|cx| Presets::of(cx).named("Rock").unwrap());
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
fn presets_are_saved_and_deleted(cx: &mut TestAppContext) {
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
    let listed = || -> Vec<(String, Value)> {
        let listed = run("app.equalizer.ls", Value::Null, &cx).unwrap();
        let listed = listed.as_array().unwrap().iter();
        listed
            .map(|preset| {
                let name = preset["name"].as_str().unwrap();
                (name.to_owned(), preset["bands"][0].clone())
            })
            .collect()
    };
    let defaults = listed();
    let own = || -> Vec<(String, Value)> {
        let mut listed = listed();
        listed.retain(|preset| !defaults.contains(preset));
        listed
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

    for name in ["", "   ", "a/b"] {
        assert!(save(name).is_err(), "{name:?}");
    }

    // Deleted, the file keeps its bands.
    let delete = |name: &str| run("app.equalizer.delete_preset", json!({"preset": name}), &cx);
    delete("kitchen").unwrap();
    assert_eq!(listed(), defaults);
    assert!(delete("kitchen").unwrap_err().is_not_found());
    let bass = on(Bands::FLAT.with_gain(0, -2.0));
    assert_eq!(equalizers(&blocks, &cx), [bass]);

    // Those that Plays comes with are changed and deleted as all others, and
    // added again, but not over one that's there.
    save("Rock").unwrap();
    assert_eq!(own(), [("Rock".to_owned(), json!(-2.0))]);
    delete("Flat").unwrap();
    delete("Jazz").unwrap();
    assert_eq!(listed().len(), defaults.len() - 2);
    let add = || run("app.equalizer.add_default_presets", Value::Null, &cx).unwrap();
    add();
    assert_eq!(own(), [("Rock".to_owned(), json!(-2.0))]);
    assert_eq!(listed().len(), defaults.len());
    delete("Rock").unwrap();
    add();
    assert_eq!(listed(), defaults);
}

/// Where the files can't be written, adding the default presets says why.
#[gpui::test]
fn default_presets_that_cant_be_added_say_why(cx: &mut TestAppContext) {
    if !permissions_hold_here() {
        return;
    }
    let (_, cx) = playing(vec![fixture("tone.m4a")], cx);
    let folder = Folder::for_test("equalizer-add-locked");
    let presets = folder.file("equalizer-presets").unwrap();
    std::fs::create_dir_all(&presets).unwrap();
    TestAppContext::update(&cx, |cx| cx.set_global(Presets::load(&folder)));
    let lock = |mode| {
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(&presets, mode).unwrap();
    };
    lock(0o500);
    let refused = run("app.equalizer.add_default_presets", Value::Null, &cx);
    lock(0o700);
    let why = refused.unwrap_err().to_string();
    assert!(why.starts_with("Can't add the default presets: "), "{why}");
}

/// The bands in Settings are a preset to save too, not those of a block with
/// its own.
#[gpui::test]
fn the_bands_in_settings_are_saved_as_a_preset(cx: &mut TestAppContext) {
    let (blocks, cx) = playing(vec![fixture("tone.m4a")], cx);
    let bands = Bands::FLAT.with_gain(9, -3.0);
    let own = json!({"band": "31", "gain": 2});
    run("block.audio.equalizer.set_band", own, &cx).unwrap();
    let set = json!({"key": "equalizer.bands", "value": bands});
    run("app.settings.set", set, &cx).unwrap();
    let save = |name: &str| run("app.equalizer.save_preset", json!({"name": name}), &cx);
    save("Kitchen").unwrap();
    let saved = cx.read(|cx| Presets::of(cx).named("Kitchen"));
    assert_eq!(saved.unwrap().bands, bands);
    let bass = on(Bands::FLAT.with_gain(0, 2.0));
    assert_eq!(equalizers(&blocks, &cx), [bass]);

    // Without its own, it has that of Settings, however often it's told.
    for _ in 0..2 {
        run("block.audio.equalizer.use_settings", Value::Null, &cx).unwrap();
        let in_settings = Equalizer { on: false, bands };
        assert_eq!(equalizers(&blocks, &cx), [in_settings]);
    }
}

/// A file with a preset is loaded for a block, or only added to the presets.
#[gpui::test]
fn a_preset_is_loaded_from_a_file(cx: &mut TestAppContext) {
    let (blocks, mut cx) = playing(vec![fixture("tone.m4a")], cx);
    let folder = test_folder("equalizer-load");
    std::fs::create_dir_all(&folder).unwrap();
    let write = |name: &str, gain: i32| {
        let path = folder.join(name);
        let text = format!("GraphicEQ: 20 {gain}; 1000 {gain}; 20000 {gain}");
        std::fs::write(&path, text).unwrap();
        path
    };
    let quiet = write("Quiet.txt", -6);
    let added = run("app.equalizer.load_preset", json!({"path": quiet}), &cx);
    assert_eq!(added.unwrap(), json!("Quiet"));
    assert_eq!(equalizers(&blocks, &cx), [Equalizer::default()]);
    let other = folder.join("other");
    std::fs::create_dir(&other).unwrap();
    std::fs::rename(write("Quiet.txt", -3), other.join("Quiet.txt")).unwrap();
    let load = json!({"path": other.join("Quiet.txt")});
    run("block.audio.equalizer.load_preset", load, &cx).unwrap();
    let quieter = on(cx.read(|cx| Presets::of(cx).named("Quiet 2").unwrap().bands));
    assert_eq!(equalizers(&blocks, &cx), [quieter]);

    // With no path, the user picks the file, or none.
    let ask = |cx: &mut VisualTestContext, answer: Option<PathBuf>| {
        run("block.audio.equalizer.load_preset", Value::Null, cx).unwrap();
        cx.simulate_paths_selection(|_| answer.map(|path| vec![path]));
        cx.run_until_parked();
    };
    ask(&mut cx, None);
    assert_eq!(equalizers(&blocks, &cx), [quieter]);
    ask(&mut cx, Some(write("Loud.txt", 5)));
    let loud = on(cx.read(|cx| Presets::of(cx).named("Loud").unwrap().bands));
    assert_eq!(equalizers(&blocks, &cx), [loud]);
    ask(&mut cx, Some(fixture("tone.m4a")));
    assert_eq!(equalizers(&blocks, &cx), [loud], "no preset in it");
    let said = blocks[0].read_with(&cx, |view, _| view.noted());
    let said = said.expect("why not");
    assert!(said.starts_with("Can't load tone.m4a: "), "{said}");

    for (path, why) in [
        ("Quiet.txt", "give a file's full path"),
        ("/gone/Quiet.txt", "Can't load Quiet.txt: No such file"),
    ] {
        for command in [
            "app.equalizer.load_preset",
            "block.audio.equalizer.load_preset",
        ] {
            let refused = run(command, json!({"path": path}), &cx).unwrap_err();
            assert!(refused.to_string().contains(why), "{command}: {refused}");
        }
    }
    assert_eq!(equalizers(&blocks, &cx), [loud]);
}

/// Without a folder, as here, there's none to show.
#[gpui::test]
fn the_folder_of_the_presets_is_shown_if_there_is_one(cx: &mut TestAppContext) {
    let (_, cx) = playing(vec![fixture("tone.m4a")], cx);
    let show = || run("app.equalizer.reveal_presets", Value::Null, &cx);
    assert!(show().is_err());
    let folder = Folder::for_test("equalizer-reveal");
    TestAppContext::update(&cx, |cx| cx.set_global(Presets::load(&folder)));
    let shown = show().unwrap();
    assert!(std::path::Path::new(shown.as_str().unwrap()).is_dir());
}
