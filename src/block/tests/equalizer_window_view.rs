use gpui::{TestAppContext, VisualTestContext, px, size};

use super::*;
use crate::api::{self, Invocation};
use crate::testing::{self, find, fixture, painted, shows};

/// A block playing `file`, and the context of its equalizer window.
fn equalizer_of(cx: &mut TestAppContext, file: &str) -> (Entity<Block>, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture(file)], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    let name = block.read_with(&cx, |block, _| block.id().to_string());
    let open = Invocation::new("block.audio.equalizer.window.on").on_block(name);
    TestAppContext::update(&cx, |cx| api::run(open, cx)).unwrap();
    cx.run_until_parked();
    let mut windows = cx.windows().into_iter();
    let handle = windows.find_map(|window| window.downcast::<EqualizerWindowView>());
    let equalizer = VisualTestContext::from_window(handle.unwrap().into(), &cx);
    equalizer.run_until_parked();
    (block, equalizer)
}

fn title(cx: &mut VisualTestContext) -> String {
    cx.update(|window, cx| {
        let view = window.root::<EqualizerWindowView>().flatten().unwrap();
        view.read(cx).title.to_string()
    })
}

/// Its title says which file it's for, and follows the block to the next one.
#[gpui::test]
fn it_is_named_after_the_file(cx: &mut TestAppContext) {
    let (block, mut cx) = equalizer_of(cx, "tone.m4a");
    let named = block.read_with(&cx, |block, _| block.header_title());
    assert_eq!(title(&mut cx), format!("Equalizer — {named}"));
    if cfg!(target_os = "macos") {
        let at = find(&mut cx, "equalizer-title");
        let mut drawn = painted(&mut cx).into_iter();
        assert!(drawn.any(|(text, over)| text == named && at.contains(&over.center())));
    }

    let other = fixture("clip.mp4");
    block.update(&mut cx, |block, cx| block.play_instead(other, cx));
    cx.run_until_parked();
    let named = block.read_with(&cx, |block, _| block.header_title());
    assert!(named.contains("clip"), "{named}");
    assert_eq!(title(&mut cx), format!("Equalizer — {named}"));

    let label = Some("Kitchen".to_owned());
    block.update(&mut cx, |block, cx| block.set_label(label, cx));
    cx.run_until_parked();
    assert_eq!(title(&mut cx), "Equalizer — Kitchen");
}

/// All its controls fit as it opens. At its smallest, the last ones are
/// scrolled to.
#[gpui::test]
fn the_controls_fit_in_the_window(cx: &mut TestAppContext) {
    let (_, mut cx) = equalizer_of(cx, "tone.m4a");
    for open in [WINDOW_SIZE, WINDOW_MIN_SIZE] {
        cx.simulate_resize(open);
        cx.run_until_parked();
        let room = cx.update(|window, _| window.viewport_size());
        assert_eq!(room, size(open.width, open.height));
        let controls = find(&mut cx, "equalizer-controls");
        assert!(controls.left() > px(0.) && controls.right() < room.width);
        if open == WINDOW_SIZE {
            assert!(controls.bottom() < room.height, "{controls:?} in {room:?}");
        }
        testing::scroll_to(&mut cx, "equalizer-bands");
        let bands = find(&mut cx, "equalizer-bands");
        assert!(bands.bottom() <= room.height, "{bands:?} in {room:?}");
        for hertz in crate::api::commands::equalizer::BAND_HERTZ {
            let fader = find(&mut cx, format!("equalizer-band-{hertz}").leak());
            assert!(bands.contains(&fader.center()), "{hertz}: {fader:?}");
        }
    }
}

/// The longest gains and names have room beside each other, however small the
/// window is, and so have the lines of the scale.
#[test]
fn no_label_covers_another() {
    let mut cx = TestAppContext::with_native_text();
    let (block, mut cx) = equalizer_of(&mut cx, "tone.m4a");
    let bands = media::Bands::new([-11.5; media::BANDS]);
    let own = crate::equalizer::OwnPresets::holding([("Quiet", bands)]);
    let quiet = crate::equalizer::preset("Quiet", &own).unwrap();
    block.update(&mut cx, |block, cx| block.set_equalizer_preset(&quiet, cx));
    cx.simulate_resize(WINDOW_MIN_SIZE);
    cx.run_until_parked();
    testing::scroll_to(&mut cx, "equalizer-bands");
    let within = find(&mut cx, "equalizer-bands");
    let mut labels = painted(&mut cx);
    labels.retain(|(_, at)| within.contains(&at.center()));
    // A gain and a name for each band, and five on the scale.
    assert_eq!(labels.len(), 2 * media::BANDS + 5, "{labels:?}");
    for (index, (text, at)) in labels.iter().enumerate() {
        assert!(within.left() <= at.left() && at.right() <= within.right());
        for (other, over) in &labels[index + 1..] {
            assert!(
                !at.intersects(over),
                "{text} at {at:?}, {other} at {over:?}"
            );
        }
    }
}

#[gpui::test]
fn the_name_of_a_preset_is_asked_over_all_of_it(cx: &mut TestAppContext) {
    let (_, mut cx) = equalizer_of(cx, "tone.m4a");
    assert!(!shows(&mut cx, "save-preset"));
    testing::click(&mut cx, "equalizer-save-preset");
    cx.run_until_parked();
    let sheet = find(&mut cx, "save-preset");
    let room = cx.update(|window, _| window.viewport_size());
    assert!(sheet.top() >= px(0.) && sheet.bottom() <= room.height);
}
