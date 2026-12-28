use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use gpui::{Entity, TestAppContext, VisualTestContext, point, px};

use super::*;
use crate::files::{Folder, permissions_hold_here, test_folder};
use crate::testing::{
    self, click, drag_by, find, fixture, open_settings, painted, press, scroll_to, shows,
};
use ui::theme::equalizer::{TOP, WINDOW_MIN_SIZE};

/// The equalizer of a block in its window, and the one in Settings.
struct Equalizers {
    block: Entity<Block>,
    window: VisualTestContext,
    settings: VisualTestContext,
}

impl Equalizers {
    fn new(file: PathBuf, cx: &mut TestAppContext) -> Self {
        let (player, mut cx) = testing::start(cx);
        player
            .update(&mut cx, |player_window, _, cx| {
                player_window.open_paths(vec![file], cx)
            })
            .unwrap();
        testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(player, 1, cx));
        let block = player
            .read_with(&cx, |player_window, _| {
                player_window.all_blocks()[0].clone()
            })
            .unwrap();
        let before = cx.windows();
        let name = block.read_with(&cx, |block, _| block.id().to_string());
        let open = Invocation::new("block.audio.equalizer.window.on").on_block(name);
        TestAppContext::update(&cx, |cx| api::run(open, cx)).unwrap();
        cx.run_until_parked();
        let mut windows = cx.windows().into_iter();
        let window = windows.find(|window| !before.contains(window)).unwrap();
        let window = VisualTestContext::from_window(window, &cx);
        let mut settings = open_settings(&mut cx);
        click(&mut settings, "pane-Audio");
        scroll_to(&mut settings, "equalizer-bands");
        Self {
            block,
            window,
            settings,
        }
    }

    /// The equalizer that the block plays with, and the one in Settings.
    fn now(&self) -> [Equalizer; 2] {
        let block = &self.block;
        let of_block = block.read_with(&self.window, |block, _| block.effects().equalizer);
        let in_settings = self.settings.read(|cx| cx.global::<Settings>().equalizer);
        [of_block, in_settings]
    }

    /// Do `act` in the window of the block and in Settings, each in front as
    /// it is.
    fn in_each(&mut self, mut act: impl FnMut(&mut VisualTestContext)) {
        for cx in [&mut self.window, &mut self.settings] {
            cx.update(|window, _| window.activate_window());
            cx.run_until_parked();
            act(cx);
            cx.run_until_parked();
        }
    }
}

/// Open the menu of the presets, and click `row` in it.
fn pick(cx: &mut VisualTestContext, row: &'static str) {
    scroll_to(cx, "equalizer-preset");
    click(cx, "equalizer-preset");
    cx.run_until_parked();
    show_in_menu(cx, row);
    click(cx, row);
    cx.run_until_parked();
    assert!(!shows(cx, row), "the menu closed");
}

/// The rows of the menu that are under the list of the presets, in their order.
const UNDER_THE_LIST: [&str; 3] = [
    "equalizer-delete-preset",
    "equalizer-reveal-presets",
    "equalizer-add-default-presets",
];

/// Scroll the list of the open menu until all of `row` shows, unless it's
/// one of the rows under the list, which always show.
fn show_in_menu(cx: &mut VisualTestContext, row: &'static str) {
    if UNDER_THE_LIST.contains(&row) {
        return;
    }
    let list = find(cx, "equalizer-presets");
    let below = find(cx, row).bottom() - list.bottom();
    if below > px(0.) {
        cx.simulate_event(gpui::ScrollWheelEvent {
            position: list.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), -below)),
            ..Default::default()
        });
        cx.run_until_parked();
    }
    let row = find(cx, row);
    assert!(list.contains(&row.center()), "{row:?} in {list:?}");
}

/// What the button of the presets says.
fn picked(cx: &mut VisualTestContext) -> String {
    scroll_to(cx, "equalizer-preset");
    let at = find(cx, "equalizer-preset");
    let mut drawn = painted(cx).into_iter();
    let (text, _) = drawn.find(|(_, over)| at.contains(&over.center())).unwrap();
    text.to_string()
}

fn drawn(cx: &mut VisualTestContext, text: &str) -> bool {
    painted(cx).iter().any(|(drawn, _)| drawn == text)
}

fn names(cx: &VisualTestContext) -> Vec<String> {
    cx.read(|cx| {
        let presets = Presets::of(cx).iter();
        presets.map(|(name, _)| name.to_owned()).collect()
    })
}

/// Delete all presets but those `kept`.
fn keep_only(kept: &[&str], cx: &mut VisualTestContext) {
    for name in names(cx) {
        if !kept.contains(&name.as_str()) {
            cx.update(|_, cx| Presets::delete(&name, cx)).unwrap();
        }
    }
    cx.run_until_parked();
}

const OFF: Equalizer = Equalizer {
    on: false,
    bands: Bands::FLAT,
};

/// Dragging a fader up makes its band louder, in steps of half a decibel, and
/// close to the middle it's as it was. It turns the equalizer on.
#[gpui::test]
fn each_band_has_a_fader(cx: &mut TestAppContext) {
    let mut both = Equalizers::new(fixture("tone.m4a"), cx);
    assert_eq!(both.now(), [OFF; 2]);
    let hertz_at = |cx: &mut VisualTestContext, hertz| {
        find(cx, format!("equalizer-band-{hertz}").leak())
            .center()
            .x
    };
    both.in_each(|cx| {
        let across = BAND_HERTZ.map(|hertz| hertz_at(cx, hertz));
        assert!(across.is_sorted(), "from the lowest on: {across:?}");
        for name in SHORT_NAMES {
            assert!(drawn(cx, name), "{name}");
        }
        assert_eq!(picked(cx), "Flat");
    });
    for (by, right) in [
        (-30., None),
        (-5_000., Some(MAX_BAND_GAIN)),
        (5_000., Some(-MAX_BAND_GAIN)),
        (f32::from(BAND_SNAP) - 0.5, Some(0.0)),
    ] {
        both.in_each(|cx| {
            scroll_to(cx, "equalizer-bands");
            drag_by(cx, "equalizer-band-16000", point(px(0.), px(by)));
        });
        for Equalizer { on, bands } in both.now() {
            let gains = bands.gains();
            let set = gains[9];
            assert!(on && set % STEP == 0.0 && gains[..9] == [0.0; 9]);
            assert!(right.map_or(set > 1.0, |right| set == right), "{by}: {set}");
        }
        // The faders of the window are taller, so each has its own gain.
        let gains = both.now().map(|equalizer| equalizer.bands.gains()[9]);
        let mut labels = gains.map(number).into_iter();
        let name = if right == Some(0.0) { "Flat" } else { "Custom" };
        both.in_each(|cx| {
            let label = labels.next().unwrap();
            assert!(drawn(cx, &label), "{label}");
            assert_eq!(picked(cx), name);
        });
    }
}

/// A new preset starts with the name of the one that was picked last, also if
/// Plays comes with it, and then takes its place.
#[gpui::test]
fn a_new_preset_is_named_after_the_one_picked_last(cx: &mut TestAppContext) {
    let mut both = Equalizers::new(fixture("tone.m4a"), cx);
    let before = names(&both.window);
    both.in_each(|cx| {
        pick(cx, "equalizer-preset-Rock");
        scroll_to(cx, "equalizer-bands");
        drag_by(cx, "equalizer-band-31", point(px(0.), px(5_000.)));
        assert_eq!(picked(cx), "Custom");
        scroll_to(cx, "equalizer-save-preset");
        click(cx, "equalizer-save-preset");
        cx.run_until_parked();
        press(cx, "enter");
        cx.run_until_parked();
        assert!(!shows(cx, "save-preset"), "saved over it");
        assert_eq!(picked(cx), "Rock");
        assert_eq!(names(cx), before);
        let rock = cx.read(|cx| Presets::of(cx).named("Rock")).unwrap();
        assert_eq!(rock.bands.gains()[0], -MAX_BAND_GAIN);
        // Deleted and added again, it is as it was at first.
        pick(cx, "equalizer-delete-preset");
        pick(cx, "equalizer-add-default-presets");
        let rock = cx.read(|cx| Presets::of(cx).named("Rock")).unwrap();
        assert!(rock.bands.gains()[0] > 0.0, "{rock:?}");
    });
}

/// Each preset can be deleted, down to the last. The last row of the menu then
/// adds those that Plays comes with, and takes no click while none is missing.
#[gpui::test]
fn the_default_presets_are_deleted_and_added_again(cx: &mut TestAppContext) {
    let mut both = Equalizers::new(fixture("tone.m4a"), cx);
    let defaults = names(&both.window);
    let add = "equalizer-add-default-presets";
    both.in_each(|cx| {
        scroll_to(cx, "equalizer-preset");
        click(cx, "equalizer-preset");
        cx.run_until_parked();
        assert!(find(cx, add).top() >= find(cx, "equalizer-reveal-presets").bottom());
        click(cx, add);
        cx.run_until_parked();
        assert!(shows(cx, add), "none is missing, so a click does nothing");
        press(cx, "escape");
        cx.run_until_parked();
        pick(cx, "equalizer-preset-Rock");
        pick(cx, "equalizer-delete-preset");
        assert_eq!(names(cx).len(), defaults.len() - 1);
        assert_eq!(picked(cx), "Custom", "the bands stay");
        keep_only(&["Flat"], cx);
        pick(cx, "equalizer-preset-Flat");
        pick(cx, "equalizer-delete-preset");
        assert_eq!(names(cx), [""; 0]);
        pick(cx, add);
        assert_eq!(names(cx), defaults);
        assert_eq!(picked(cx), "Flat");
    });
}

/// Of two presets with the same bands, the one that was picked is shown,
/// checked and deleted. Once it's gone, that's the other.
#[gpui::test]
fn the_one_picked_is_shown_though_another_has_its_bands(cx: &mut TestAppContext) {
    let mut both = Equalizers::new(fixture("tone.m4a"), cx);
    both.in_each(|cx| {
        cx.update(|_, cx| Presets::save("My Preset", Bands::FLAT, cx))
            .unwrap();
        assert_eq!(picked(cx), "Flat", "the first by name");
        pick(cx, "equalizer-preset-My Preset");
        assert_eq!(picked(cx), "My Preset");
        click(cx, "equalizer-preset");
        cx.run_until_parked();
        assert!(testing::checked(cx, "equalizer-preset-My Preset"));
        assert!(!testing::checked(cx, "equalizer-preset-Flat"));
        press(cx, "escape");
        cx.run_until_parked();
        pick(cx, "equalizer-delete-preset");
        assert_eq!(picked(cx), "Flat");
        assert!(!names(cx).contains(&"My Preset".to_owned()));

        // With other bands, it isn't that one.
        pick(cx, "equalizer-preset-Rock");
        assert_eq!(picked(cx), "Rock");
    });
}

/// A drag in Settings shows and is heard as it goes on, and is one change of
/// the settings, once it's let go.
#[gpui::test]
fn a_drag_in_settings_is_saved_once(cx: &mut TestAppContext) {
    let mut both = Equalizers::new(fixture("tone.m4a"), cx);
    let cx = &mut both.settings;
    cx.update(|window, cx| {
        window.activate_window();
        api::hooks::record(cx);
    });
    cx.run_until_parked();
    let from = find(cx, "equalizer-band-500-knob").center();
    let at = testing::hold_from(cx, from, point(px(0.), px(-30.)));
    cx.run_until_parked();
    let held = cx.read(|cx| cx.global::<Settings>().equalizer);
    assert!(held.on && held.bands.gains()[4] > 1.0, "{held:?}");
    let heard = both.block.read_with(cx, |block, _| block.effects());
    assert_eq!(heard.equalizer, held, "while it's held");
    let set = |cx: &mut VisualTestContext| -> Vec<Value> {
        let recorded = cx.update(|_, cx| api::hooks::recorded(cx));
        let set = (recorded.into_iter()).filter(|run| run.command == "app.settings.set");
        set.map(|run| run.args).collect()
    };
    assert_eq!(set(cx), [Value::Null; 0], "not while it's held");
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    let bands = cx.read(|cx| cx.global::<Settings>().equalizer.bands);
    assert_eq!(bands, held.bands);
    assert_eq!(set(cx), [json!({"key": "equalizer.bands", "value": bands})]);
}

/// Each says and changes its own equalizer, not the other's.
#[gpui::test]
fn the_switch_and_the_presets_set_their_own_equalizer(cx: &mut TestAppContext) {
    let mut both = Equalizers::new(fixture("tone.m4a"), cx);
    let bass = both
        .window
        .read(|cx| Presets::of(cx).named("Bass Boost"))
        .unwrap()
        .bands;
    let boosted = Equalizer {
        on: true,
        bands: bass,
    };
    pick(&mut both.window, "equalizer-preset-Bass Boost");
    assert_eq!(both.now(), [boosted, OFF]);
    assert_eq!(picked(&mut both.window), "Bass Boost");
    assert_eq!(picked(&mut both.settings), "Flat");
    pick(&mut both.settings, "equalizer-preset-Bass Boost");
    assert_eq!(both.now(), [boosted; 2]);

    // Off, it keeps the bands.
    both.in_each(|cx| {
        scroll_to(cx, "equalizer");
        click(cx, "equalizer");
    });
    let kept = Equalizer {
        on: false,
        ..boosted
    };
    assert_eq!(both.now(), [kept; 2]);
    both.in_each(|cx| {
        assert_eq!(picked(cx), "Bass Boost");
        click(cx, "equalizer-preset");
        cx.run_until_parked();
        assert!(testing::checked(cx, "equalizer-preset-Bass Boost"));
        press(cx, "escape");
        cx.run_until_parked();
        assert!(!shows(cx, "equalizer-reveal-presets"));
    });
    assert_eq!(both.now(), [kept; 2]);
}

/// The bands are saved under the name typed, not under one that no preset can
/// have, and the preset is deleted again. The bands stay.
#[gpui::test]
fn the_bands_are_saved_as_a_preset_and_deleted(cx: &mut TestAppContext) {
    let mut both = Equalizers::new(fixture("tone.m4a"), cx);
    both.in_each(|cx| {
        scroll_to(cx, "equalizer-bands");
        drag_by(cx, "equalizer-band-31", point(px(0.), px(-20.)));
    });
    let bands = both.now();
    keep_only(&[], &mut both.window);
    both.in_each(|cx| {
        scroll_to(cx, "equalizer-save-preset");
        click(cx, "equalizer-save-preset");
        cx.run_until_parked();
        assert!(shows(cx, "save-preset"));
        press(cx, "escape");
        cx.run_until_parked();
        assert!(!shows(cx, "save-preset"));
        assert_eq!(names(cx), [""; 0]);

        click(cx, "equalizer-save-preset");
        cx.run_until_parked();
        press(cx, "enter");
        assert!(drawn(cx, "Type a name for the preset."));
        cx.simulate_input("Rock/");
        press(cx, "enter");
        cx.run_until_parked();
        assert!(shows(cx, "save-preset-error"), "no file has this name");
        press(cx, "backspace");
        cx.simulate_input(" at Home");
        click(cx, "name-confirm");
        cx.run_until_parked();
        assert!(!shows(cx, "save-preset"));
        assert_eq!(names(cx), ["Rock at Home"]);
        assert_eq!(picked(cx), "Rock at Home");

        // Changed and saved again, its name is there already.
        scroll_to(cx, "equalizer-save-preset");
        click(cx, "equalizer-save-preset");
        cx.run_until_parked();
        press(cx, "enter");
        cx.run_until_parked();
        assert!(!shows(cx, "save-preset"));
        assert_eq!(names(cx), ["Rock at Home"]);

        pick(cx, "equalizer-delete-preset");
        assert_eq!(names(cx), [""; 0]);
        assert_eq!(picked(cx), "Custom");
    });
    assert_eq!(both.now(), bands);
}

/// A preset from a file joins the user's and is picked. One that has none
/// says so, and picking no file changes nothing.
#[gpui::test]
fn a_preset_is_loaded_from_a_file(cx: &mut TestAppContext) {
    let mut both = Equalizers::new(fixture("tone.m4a"), cx);
    keep_only(&[], &mut both.window);
    let folder = test_folder("equalizer-view-load");
    std::fs::create_dir_all(&folder).unwrap();
    let write = |name: &str, text: &str| {
        let path = folder.join(name);
        std::fs::write(&path, text).unwrap();
        path
    };
    let file = write(
        "HD 600.txt",
        "Preamp: -6 dB\nFilter 1: ON PK Fc 31 Hz Gain 6 dB Q 1.41\n",
    );
    let notes = write("notes.txt", "Buy milk");
    let ask = |cx: &mut VisualTestContext, answer: Option<&PathBuf>| {
        scroll_to(cx, "equalizer-load-preset");
        click(cx, "equalizer-load-preset");
        cx.run_until_parked();
        cx.simulate_paths_selection(|options| {
            assert!(options.files && !options.directories && !options.multiple);
            answer.map(|path| vec![path.clone()])
        });
        cx.run_until_parked();
    };
    both.in_each(|cx| {
        ask(cx, None);
        ask(cx, Some(&notes));
        let (why, _) = cx.pending_prompt().expect("a warning");
        assert_eq!(
            why,
            "Can't load notes.txt: it has no filters of an equalizer"
        );
        cx.simulate_prompt_answer("Ok");
        cx.run_until_parked();
    });
    assert_eq!(both.now(), [OFF; 2]);
    both.in_each(|cx| {
        ask(cx, Some(&file));
        assert!(!cx.has_pending_prompt());
        assert_eq!(names(cx), ["HD 600"]);
        assert_eq!(picked(cx), "HD 600");
    });
    for Equalizer { on, bands } in both.now() {
        assert!(on && (bands.gains()[0] - 6.0).abs() < 0.5, "{bands:?}");
    }
}

/// A file that the user puts in the folder is in the menu as it opens. One
/// that can't be deleted says so, and stays.
#[gpui::test]
fn the_menu_has_the_files_as_they_are(cx: &mut TestAppContext) {
    let mut both = Equalizers::new(fixture("tone.m4a"), cx);
    let folder = Folder::for_test("equalizer-view-files");
    let presets = folder.file("equalizer-presets").unwrap();
    std::fs::create_dir_all(&presets).unwrap();
    let store = Presets::load(&folder);
    both.window.update(|_, cx| cx.set_global(store));
    std::fs::write(presets.join("Desk.txt"), "GraphicEQ: 20 6; 1000 0; 20000 0").unwrap();
    pick(&mut both.window, "equalizer-preset-Desk");
    assert_eq!(picked(&mut both.window), "Desk");
    if !permissions_hold_here() {
        return;
    }
    let lock = |mode| {
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(&presets, mode).unwrap();
    };
    lock(0o500);
    pick(&mut both.window, "equalizer-delete-preset");
    lock(0o700);
    let (why, _) = both.window.pending_prompt().expect("a warning");
    assert!(why.contains("Can't delete the preset"), "{why}");
    both.window.simulate_prompt_answer("Ok");
    both.window.run_until_parked();
    lock(0o500);
    pick(&mut both.window, "equalizer-add-default-presets");
    lock(0o700);
    let (why, _) = both.window.pending_prompt().expect("a warning");
    assert!(why.contains("Can't add the default presets"), "{why}");
    assert_eq!(names(&both.window), ["Desk"]);
}

/// With more presets than fit, their menu scrolls, and all of it is in the
/// window, however small that is.
#[gpui::test]
fn the_menu_of_many_presets_stays_in_the_window(cx: &mut TestAppContext) {
    let mut both = Equalizers::new(fixture("tone.m4a"), cx);
    let many: Vec<String> = (0..40).map(|number| format!("Own {number:02}")).collect();
    let bands = (0..40).map(|number| Bands::FLAT.with_gain(0, number as f32 / 10.));
    let presets = Presets::holding(many.iter().map(String::as_str).zip(bands));
    both.window.update(|_, cx| cx.set_global(presets));
    both.window.simulate_resize(WINDOW_MIN_SIZE);
    both.in_each(|cx| {
        // The last one can be picked, and then deleted, in the same menu.
        pick(cx, "equalizer-preset-Own 39");
        assert_eq!(picked(cx), "Own 39");
        click(cx, "equalizer-preset");
        cx.run_until_parked();
        let height = cx.update(|window, _| window.viewport_size().height);
        let list = find(cx, "equalizer-presets");
        let delete = find(cx, "equalizer-delete-preset");
        let last = find(cx, "equalizer-add-default-presets");
        // Not over the title bar, where the buttons of the window are.
        assert!(list.top() >= TOP, "{list:?}");
        assert!(list.bottom() <= delete.top() && delete.bottom() <= last.top());
        let bottom = last.bottom() + menu::WINDOW_MARGIN;
        assert!(bottom <= height, "{last:?} in {height}");
        assert!(list.size.height > last.size.height * 4., "{list:?}");
        press(cx, "escape");
    });
}

/// Tab goes through the controls, the arrows move a fader, and the keys come
/// back to the button once its sheet closes.
#[gpui::test]
fn the_keys_reach_each_control(cx: &mut TestAppContext) {
    let mut both = Equalizers::new(fixture("tone.m4a"), cx);
    both.in_each(|cx| {
        testing::tab_to(cx, "equalizer");
        press(cx, "space");
        cx.run_until_parked();
        testing::tab_to(cx, "equalizer-band-125-knob");
        press(cx, "up");
        cx.run_until_parked();
        press(cx, "up");
        cx.run_until_parked();
    });
    for Equalizer { on, bands } in both.now() {
        let gains = bands.gains();
        assert!(on && gains[2] > 0.0 && gains[3..] == [0.0; 7], "{gains:?}");
    }
    both.in_each(|cx| {
        testing::tab_to(cx, "equalizer-save-preset");
        press(cx, "enter");
        cx.run_until_parked();
        assert!(shows(cx, "save-preset"));
        press(cx, "escape");
        cx.run_until_parked();
        let ringed = testing::ringed(cx, &["equalizer-save-preset", "equalizer-load-preset"]);
        assert_eq!(ringed, Some("equalizer-save-preset"));
        press(cx, "tab");
        cx.run_until_parked();
        let ringed = testing::ringed(cx, &["equalizer-save-preset", "equalizer-load-preset"]);
        assert_eq!(ringed, Some("equalizer-load-preset"));
    });
}

/// Without sound there's nothing to change, and the window says why.
#[gpui::test]
fn a_file_without_sound_takes_no_equalizer(cx: &mut TestAppContext) {
    let mut both = Equalizers::new(testing::silent_clip(), cx);
    let window = &mut both.window;
    assert!(drawn(window, "This file has no sound"));
    window.update(|_, cx| api::hooks::record(cx));
    click(window, "equalizer");
    window.run_until_parked();
    let sent = window.update(|_, cx| api::hooks::recorded(cx));
    assert!(sent.is_empty(), "{sent:?}");
    assert_eq!(both.now()[0], OFF);
    assert!(!drawn(&mut both.settings, "This file has no sound"));
}

/// Another way to set the equalizer shows at once.
#[gpui::test]
fn it_shows_what_changed_elsewhere(cx: &mut TestAppContext) {
    let mut both = Equalizers::new(fixture("tone.m4a"), cx);
    let rock = json!({"preset": "Rock"});
    let set = Invocation::new("app.audio.equalizer.set_preset").with_args(rock);
    TestAppContext::update(&both.window, |cx| api::run(set, cx)).unwrap();
    both.window.run_until_parked();
    // It drew itself again for it.
    let drew = |cx: &mut VisualTestContext, name| {
        let last = cx.update(|window, _| window.painted_text());
        assert!(last.iter().any(|(text, _)| text == name), "{last:?}");
    };
    drew(&mut both.window, "Rock");
    assert_eq!(picked(&mut both.window), "Rock");
    let bands = both.now()[0].bands;
    let set = json!({"key": "equalizer.bands", "value": bands});
    let set = Invocation::new("app.settings.set").with_args(set);
    TestAppContext::update(&both.settings, |cx| api::run(set, cx)).unwrap();
    both.settings.run_until_parked();
    assert_eq!(picked(&mut both.settings), "Rock");

    let louder = json!({"band": BAND_HERTZ[0], "gain": 12});
    let set = Invocation::new("app.audio.equalizer.set_band").with_args(louder);
    TestAppContext::update(&both.window, |cx| api::run(set, cx)).unwrap();
    both.window.run_until_parked();
    drew(&mut both.window, "Custom");
    let presets = Presets::holding([("Mine", both.now()[0].bands)]);
    both.window.update(|_, cx| cx.set_global(presets));
    both.window.run_until_parked();
    drew(&mut both.window, "Mine");
}

/// A double click on a band sets it to zero, and the others stay.
#[gpui::test]
fn a_double_click_on_a_band_sets_it_to_zero(cx: &mut TestAppContext) {
    let mut both = Equalizers::new(fixture("tone.m4a"), cx);
    both.in_each(|cx| {
        scroll_to(cx, "equalizer-bands");
        for band in ["equalizer-band-62", "equalizer-band-500"] {
            drag_by(cx, band, point(px(0.), px(-30.)));
        }
    });
    let set = both.now();
    // Below the knob, where one click alone makes the band quieter.
    both.in_each(|cx| testing::double_click(cx, "equalizer-band-500"));
    for (before, now) in set.into_iter().zip(both.now()) {
        assert!(before.bands.gains()[4] > 1.0, "{before:?}");
        let bands = before.bands.with_gain(4, 0.0);
        assert_eq!(now, Equalizer { on: true, bands });
    }
}

/// While the equalizer in Settings is on, a block has it or its own, and its
/// menu says which and goes back to that in Settings.
#[gpui::test]
fn the_menu_of_a_block_has_the_equalizer_in_settings(cx: &mut TestAppContext) {
    let mut both = Equalizers::new(fixture("tone.m4a"), cx);
    let row = "equalizer-as-in-settings";
    both.in_each(|cx| {
        click(cx, "equalizer-preset");
        cx.run_until_parked();
        assert!(!shows(cx, row), "there is none to have");
        press(cx, "escape");
    });
    pick(&mut both.settings, "equalizer-preset-Rock");
    let [of_block, rock] = both.now();
    assert!(of_block == rock && rock.on);
    assert_eq!(picked(&mut both.window), "As in Settings");
    assert_eq!(picked(&mut both.settings), "Rock");

    pick(&mut both.window, "equalizer-preset-Jazz");
    let [jazz, in_settings] = both.now();
    assert!(jazz != rock && in_settings == rock);
    assert_eq!(picked(&mut both.window), "Jazz");
    let checked = |cx: &mut VisualTestContext| {
        click(cx, "equalizer-preset");
        cx.run_until_parked();
        let checked = testing::checked(cx, row);
        press(cx, "escape");
        cx.run_until_parked();
        checked
    };
    assert!(!checked(&mut both.window));
    pick(&mut both.window, row);
    assert_eq!(both.now(), [rock; 2]);
    assert!(checked(&mut both.window));
    click(&mut both.settings, "equalizer-preset");
    both.settings.run_until_parked();
    assert!(!shows(&mut both.settings, row), "it is that in Settings");
}

/// The background of the block shows through the buttons in its window. In
/// Settings, they're as all others there.
#[gpui::test]
fn the_buttons_blend_into_the_window_of_a_block(cx: &mut TestAppContext) {
    let mut equalizers = Equalizers::new(fixture("tone.m4a"), cx);
    let mut fills = Vec::new();
    equalizers.in_each(|cx| {
        scroll_to(cx, "equalizer-preset");
        let ids = [
            "equalizer-preset",
            "equalizer-save-preset",
            "equalizer-load-preset",
        ];
        let buttons = ids.map(|id| find(cx, id));
        fills.push(cx.update(|window, cx| {
            let theme = Theme::get(window, cx);
            let look = [theme.field, theme.surface].map(gpui::Background::from);
            let drawn = window.painted_quads();
            buttons.map(|button| {
                let fill = drawn.iter().find(|(at, _)| *at == button).unwrap().1;
                look.map(|look| fill == look)
            })
        }));
    });
    let (see_through, opaque) = ([true, false], [false, true]);
    assert_eq!(fills, [[see_through; 3], [opaque; 3]]);
}

/// More room makes the bands taller in the window of a block only. In
/// Settings, they're no taller than they need to be.
#[gpui::test]
fn the_bands_grow_in_the_window_of_a_block_only(cx: &mut TestAppContext) {
    let mut both = Equalizers::new(fixture("tone.m4a"), cx);
    let more = px(150.);
    let (mut grown, mut last) = (Vec::new(), px(0.));
    both.in_each(|cx| {
        let height = |cx: &mut VisualTestContext| find(cx, "equalizer-band-1000").size.height;
        let before = height(cx);
        let mut room = cx.update(|window, _| window.viewport_size());
        room.height += more;
        cx.simulate_resize(room);
        cx.run_until_parked();
        last = height(cx);
        grown.push(last - before);
    });
    assert_eq!(grown, [more, px(0.)]);
    assert_eq!(last, ComponentSize::default().pick(FADER_HEIGHT));
}
