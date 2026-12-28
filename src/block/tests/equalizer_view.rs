use gpui::{Entity, TestAppContext, VisualTestContext, point, px};

use super::*;
use crate::block::Block;
use crate::block::console_window_view::tests::{console_of, drawn, refreshed, text_in};
use crate::settings::Save;
use crate::testing::{self, click, drag_by, press, scroll_to, shows};
use media::Equalizer;

fn equalizer(block: &Entity<Block>, cx: &VisualTestContext) -> Equalizer {
    block.read_with(cx, |block, _| block.effects().equalizer)
}

/// Click `row` in the menu of the presets, which shows.
fn pick(console: &mut VisualTestContext, row: &'static str) {
    scroll_to(console, "equalizer-preset");
    click(console, "equalizer-preset");
    refreshed(console);
    click(console, row);
    refreshed(console);
}

fn own(cx: &VisualTestContext) -> Vec<String> {
    cx.read(|cx| {
        cx.global::<Settings>()
            .equalizer_presets
            .keys()
            .cloned()
            .collect()
    })
}

/// The bands show while the equalizer is on, and each one's slider sets it.
#[gpui::test]
fn each_band_has_a_slider_while_the_equalizer_is_on(cx: &mut TestAppContext) {
    let (_, block, mut console) = console_of(cx, "tone.m4a");
    scroll_to(&mut console, "equalizer");
    assert!(!shows(&mut console, "equalizer-bands"));
    click(&mut console, "equalizer");
    refreshed(&mut console);
    assert!(shows(&mut console, "equalizer-bands"));
    assert_eq!(text_in(&mut console, "equalizer-preset"), ["Flat"]);
    for name in BAND_NAMES {
        assert!(drawn(&mut console, name), "{name}");
    }

    // To the right it's louder, to the left quieter, in steps of half a
    // decibel, and close to the middle none.
    scroll_to(&mut console, "equalizer-band-16000");
    let slide = |console: &mut VisualTestContext, by: f32| {
        drag_by(console, "equalizer-band-16000", point(px(by), px(0.)));
        refreshed(console);
        equalizer(&block, console).bands.gains()
    };
    let louder = slide(&mut console, 40.);
    assert!(louder[9] > 1.0, "{louder:?}");
    assert_eq!(louder[9] % STEP, 0.0);
    assert_eq!(louder[..9], [0.0; 9]);
    assert!(drawn(&mut console, &gain_label(louder[9])));
    assert_eq!(text_in(&mut console, "equalizer-preset"), ["Custom"]);
    assert_eq!(slide(&mut console, 5_000.)[9], MAX_BAND_GAIN);
    assert_eq!(slide(&mut console, -5_000.)[9], -MAX_BAND_GAIN);
    let beside = f32::from(BAND_SNAP) - 0.5;
    assert_eq!(slide(&mut console, beside)[9], 0.0, "on the notch");

    scroll_to(&mut console, "equalizer");
    click(&mut console, "equalizer");
    refreshed(&mut console);
    assert!(!shows(&mut console, "equalizer-bands"));
}

#[gpui::test]
fn a_preset_is_picked_from_the_menu(cx: &mut TestAppContext) {
    let (_, block, mut console) = console_of(cx, "tone.m4a");
    scroll_to(&mut console, "equalizer");
    click(&mut console, "equalizer");
    refreshed(&mut console);
    pick(&mut console, "equalizer-preset-Bass Boost");
    let boost = console
        .read(|cx| equalizer::preset("Bass Boost", &cx.global::<Settings>().equalizer_presets));
    assert_eq!(equalizer(&block, &console).bands, boost.unwrap().bands);
    assert_eq!(text_in(&mut console, "equalizer-preset"), ["Bass Boost"]);
    // Its menu closed, and Escape closes it too, or a click beside it.
    assert!(!shows(&mut console, "equalizer-save-preset"));
    click(&mut console, "equalizer-preset");
    refreshed(&mut console);
    assert!(testing::checked(
        &mut console,
        "equalizer-preset-Bass Boost"
    ));
    assert!(
        !shows(&mut console, "equalizer-delete-preset"),
        "not the user's"
    );
    click(&mut console, "transport");
    refreshed(&mut console);
    assert!(!shows(&mut console, "equalizer-save-preset"));
}

/// The bands are saved under a name typed, not one that's taken, and the
/// preset is deleted again.
#[gpui::test]
fn the_bands_are_saved_as_a_preset_and_deleted(cx: &mut TestAppContext) {
    let (_, block, mut console) = console_of(cx, "tone.m4a");
    let bands = Bands::FLAT.with_gain(0, 6.0);
    block.update(&mut console, |block, cx| {
        block.set_equalizer_band(0, 6.0, cx)
    });
    refreshed(&mut console);

    pick(&mut console, "equalizer-save-preset");
    assert!(shows(&mut console, "save-preset"));
    press(&mut console, "escape");
    refreshed(&mut console);
    assert!(!shows(&mut console, "save-preset"));
    assert_eq!(own(&console), [""; 0]);

    pick(&mut console, "equalizer-save-preset");
    press(&mut console, "enter");
    assert!(drawn(&mut console, "Type a name for the preset."));
    console.simulate_input("Rock");
    press(&mut console, "enter");
    assert!(shows(&mut console, "save-preset-error"), "it's taken");
    console.simulate_input(" at Home");
    click(&mut console, "name-confirm");
    refreshed(&mut console);
    assert!(!shows(&mut console, "save-preset"));
    assert_eq!(own(&console), ["Rock at Home"]);
    assert_eq!(text_in(&mut console, "equalizer-preset"), ["Rock at Home"]);

    pick(&mut console, "equalizer-delete-preset");
    assert_eq!(own(&console), [""; 0]);
    assert_eq!(text_in(&mut console, "equalizer-preset"), ["Custom"]);
    assert_eq!(equalizer(&block, &console), Equalizer { on: true, bands });
}

/// With more presets than fit, their menu scrolls and stays in the window.
#[gpui::test]
fn the_menu_of_many_presets_stays_in_the_window(cx: &mut TestAppContext) {
    let (_, block, mut console) = console_of(cx, "tone.m4a");
    console.update(|_, cx| {
        Settings::update(cx, Save::Later, |settings| {
            for number in 0..40 {
                let bands = Bands::FLAT.with_gain(0, number as f32 / 10.);
                (settings.equalizer_presets).insert(format!("Own {number:02}"), bands);
            }
        });
        block.update(cx, |block, cx| block.turn_equalizer(|_| true, cx));
    });
    refreshed(&mut console);
    scroll_to(&mut console, "equalizer-preset");
    click(&mut console, "equalizer-preset");
    refreshed(&mut console);
    let height = console.update(|window, _| window.viewport_size().height);
    let save = testing::find(&mut console, "equalizer-save-preset");
    assert!(save.bottom() <= height, "{save:?} in {height}");
    let first = testing::find(&mut console, "equalizer-preset-Flat");
    assert!(first.top() >= px(0.), "{first:?}");
}
