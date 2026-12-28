use std::collections::BTreeMap;

use gpui::{TestAppContext, VisualTestContext, px, size};

use super::*;
use crate::settings::Save;
use crate::testing::{self, click, open_settings, painted, shows};
use media::output::DeviceInfo;

#[gpui::test]
fn each_screen_is_listed_to_pick_what_its_speakers_do(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    // Two TVs of a kind, named alike, and so picked for together.
    cx.add_display(size(px(1920.), px(1080.)));
    cx.add_display(size(px(1920.), px(1080.)));
    cx.update(|_, cx| {
        let mut connected = screens::list(cx);
        for screen in &mut connected[1..] {
            screen.name = "LG TV".into();
        }
        screens::hooks::remember(connected, cx);
        let speakers = DeviceInfo {
            id: "tv".into(),
            name: "LG TV".into(),
            bluetooth: false,
            built_in_speakers: false,
        };
        AudioEngine::set_devices(vec![speakers], cx);
        Settings::update(cx, Save::Later, |s| {
            s.screen_speakers = BTreeMap::from([
                ("Projector".to_owned(), ScreenSpeakers::Always),
                ("Old TV".to_owned(), ScreenSpeakers::Default),
            ]);
        });
    });
    let mut settings = open_settings(&mut cx);
    let picked = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| cx.global::<Settings>().screen_speakers.clone())
    };
    let rows = |cx: &mut VisualTestContext| {
        ["screen-speakers-2-Default", "screen-speakers-3-Default"].map(|row| shows(cx, row))
    };
    click(&mut settings, "pane-Audio");
    testing::scroll_to(&mut settings, "screen-speakers-2-Always");
    // The window's screen, the TVs', and one set that isn't connected, but
    // not one on Default.
    let hints: Vec<String> = painted(&mut settings)
        .into_iter()
        .map(|(text, _)| text.to_string())
        .collect();
    for hint in [
        "No speakers of its own",
        "Its speakers: LG TV",
        "Not connected",
    ] {
        assert!(hints.iter().any(|text| text == hint), "{hint}");
    }
    assert_eq!(rows(&mut settings), [true, false]);

    click(&mut settings, "screen-speakers-1-Never");
    let never = ("LG TV".to_owned(), ScreenSpeakers::Never);
    let always = ("Projector".to_owned(), ScreenSpeakers::Always);
    let old = ("Old TV".to_owned(), ScreenSpeakers::Default);
    assert_eq!(
        picked(&mut settings),
        BTreeMap::from([never.clone(), always, old.clone()])
    );
    assert_eq!(rows(&mut settings), [true, false], "listed once");
    // Back to Default, not kept, and so no longer listed if unplugged.
    click(&mut settings, "screen-speakers-2-Default");
    assert_eq!(picked(&mut settings), BTreeMap::from([never, old.clone()]));
    assert_eq!(rows(&mut settings), [false, false]);
    click(&mut settings, "screen-speakers-1-Default");
    assert_eq!(picked(&mut settings), BTreeMap::from([old]));
    assert!(
        shows(&mut settings, "screen-speakers-1-Default"),
        "the TVs', listed still"
    );
}

#[gpui::test]
fn new_files_play_at_the_same_loudness_if_its_turned_on(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let on = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().same_loudness);
    click(&mut settings, "pane-Audio");
    testing::scroll_to(&mut settings, "same-loudness");
    assert!(!on(&mut settings), "off by default");
    click(&mut settings, "same-loudness");
    assert!(on(&mut settings));
    click(&mut settings, "same-loudness");
    assert!(!on(&mut settings));

    // Set to what isn't on or off, it's left as it was.
    let set = crate::api::Invocation::new("app.settings.set")
        .with_args(serde_json::json!({"key": "same_loudness", "value": -18}));
    let done = TestAppContext::update(&settings, |cx| crate::api::run(set, cx));
    assert!(done.is_err(), "refused: {done:?}");
    assert!(!on(&mut settings));
}

/// The equalizer for new files is set there, and kept in the settings.
#[gpui::test]
fn new_files_have_the_equalizer_that_is_set(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let now = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().equalizer);
    click(&mut settings, "pane-Audio");
    testing::scroll_to(&mut settings, "equalizer");
    click(&mut settings, "equalizer");
    settings.run_until_parked();
    assert!(now(&mut settings).on);
    testing::scroll_to(&mut settings, "equalizer-bands");
    let up = gpui::point(px(0.), px(-20.));
    testing::drag_by(&mut settings, "equalizer-band-62", up);
    settings.run_until_parked();
    let gains = now(&mut settings).bands.gains();
    assert!(gains[1] > 1.0 && gains[2..] == [0.0; 8], "{gains:?}");

    // What to call a preset is asked over all of Settings, not in the pane.
    testing::scroll_to(&mut settings, "equalizer-save-preset");
    click(&mut settings, "equalizer-save-preset");
    settings.run_until_parked();
    let sheet = testing::find(&mut settings, "save-preset");
    let room = settings.update(|window, _| window.viewport_size());
    assert!(sheet.top() >= px(0.) && sheet.bottom() <= room.height);
    let middle = (sheet.center().x - room.width / 2.).abs();
    assert!(middle < px(2.), "{sheet:?} in {room:?}");
}
