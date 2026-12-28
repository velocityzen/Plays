use gpui::{TestAppContext, VisualTestContext, px, size};

use super::*;
use crate::api::{self, Invocation};
use crate::settings::Save;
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
    let equalizer = opened_for(&block, &cx);
    (block, equalizer)
}

/// The context of the equalizer window of `block`, opened for it.
fn opened_for(block: &Entity<Block>, cx: &VisualTestContext) -> VisualTestContext {
    let name = block.read_with(cx, |block, _| block.id().to_string());
    let open = Invocation::new("block.audio.equalizer.window.on").on_block(name);
    TestAppContext::update(cx, |cx| api::run(open, cx)).unwrap();
    cx.run_until_parked();
    let mut windows = cx.windows().into_iter();
    let handle = windows.find_map(|window| window.downcast::<EqualizerWindowView>());
    let equalizer = VisualTestContext::from_window(handle.unwrap().into(), cx);
    equalizer.run_until_parked();
    equalizer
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

/// The bands take all the height there is, with each line of the scale beside
/// where a knob is with its gain. They're never too short to be set.
#[gpui::test]
fn the_bands_fill_the_window(cx: &mut TestAppContext) {
    let (block, mut cx) = equalizer_of(cx, "tone.m4a");
    let gains = [-12., 0., 12., 0., 0., 0., 0., 0., 0., 0.];
    let own = crate::equalizer::OwnPresets::holding([("Ends", media::Bands::new(gains))]);
    let ends = crate::equalizer::preset("Ends", &own).unwrap();
    block.update(&mut cx, |block, cx| block.set_equalizer_preset(&ends, cx));
    let mut under = Vec::new();
    for height in [340., 341., 500., 1_200.] {
        cx.simulate_resize(size(WINDOW_SIZE.width, px(height)));
        cx.run_until_parked();
        let bands = find(&mut cx, "equalizer-bands");
        let fader = find(&mut cx, "equalizer-band-31");
        under.push(px(height) - bands.bottom());
        assert!(bands.bottom() - fader.bottom() < px(40.), "{height}");
        let scale = painted(&mut cx);
        for (line, knob) in [
            ("−12", "equalizer-band-31-knob"),
            ("0", "equalizer-band-62-knob"),
            ("+12", "equalizer-band-125-knob"),
        ] {
            let knob = find(&mut cx, knob).center();
            let mut lines = scale.iter().filter(|(text, _)| text == line);
            let (_, at) = lines.find(|(_, at)| at.right() < fader.left()).unwrap();
            let beside = (at.center().y - knob.y).abs();
            assert!(beside <= px(1.), "{line} is {beside} off, {height} high");
        }
    }
    assert!(under.iter().all(|room| *room == under[0]), "{under:?}");

    cx.simulate_resize(WINDOW_MIN_SIZE);
    cx.run_until_parked();
    let fader = find(&mut cx, "equalizer-band-31");
    let shortest = ui::theme::controls::FADER_HEIGHT[1];
    assert!(fader.size.height >= shortest, "{fader:?}");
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

/// The blurs of covers that fill the window as it's drawn, the last over the
/// others.
fn blurs(cx: &mut VisualTestContext) -> Vec<gpui::ImageId> {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    cx.update(|window, cx| {
        let view = window.root::<EqualizerWindowView>().flatten().unwrap();
        let shown = view.read(cx).cover_background.shown(ui::now(cx));
        shown.into_iter().map(|(image, _)| image.id).collect()
    })
}

/// The window of a sound file with a cover is filled with its blur, as the
/// block is, while Music Mode says so. It fades into the next file's.
#[gpui::test]
fn the_blur_of_the_cover_fills_the_window(cx: &mut TestAppContext) {
    let (_, cx, block) = testing::playing_with_a_cover(cx, "equalizer-cover-1");
    let mut cx = opened_for(&block, &cx);
    let first = blurs(&mut cx);
    assert_eq!(first.len(), 1);
    assert_eq!(blurs(&mut cx), first, "made once");

    let fill = |cover_background: bool, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            Settings::update(cx, Save::Later, |s| {
                s.music_mode.cover_background = cover_background;
            });
        });
        blurs(cx)
    };
    assert_eq!(fill(false, &mut cx), []);
    let again = fill(true, &mut cx);
    assert_eq!(again.len(), 1);

    let greens = [[30, 200, 40], [20, 160, 60]];
    let next = testing::sound_with_a_cover_of("equalizer-cover-2", greens);
    let goes_on = |next: std::path::PathBuf, cx: &mut VisualTestContext| {
        block.update(cx, |block, cx| block.play_instead(next, cx));
        testing::wait_until(cx, |cx| {
            block.read_with(cx, |block, _| {
                block.player().is_known() && block.player().cover_known()
            })
        });
        blurs(cx)
    };
    let fading = goes_on(next, &mut cx);
    assert!(fading.len() == 2 && fading[0] == again[0], "{fading:?}");
    testing::step_clock(&mut cx, COVER_TURN);
    assert_eq!(blurs(&mut cx), fading[1..]);

    // A video's window is plain, whatever played before it.
    assert_eq!(goes_on(fixture("clip.mp4"), &mut cx), []);
}

#[gpui::test]
fn without_a_cover_the_window_is_plain(cx: &mut TestAppContext) {
    let (_, mut cx) = equalizer_of(cx, "tone.m4a");
    assert_eq!(blurs(&mut cx), []);
}
