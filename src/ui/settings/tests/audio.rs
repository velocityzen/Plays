use std::collections::BTreeMap;

use gpui::{TestAppContext, VisualTestContext, px, size};

use super::*;
use crate::media::output::DeviceInfo;
use crate::ui::testing::{self, click, open_settings, painted, shows};

#[gpui::test]
fn each_display_is_listed_to_pick_what_its_speakers_do(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    // Two TVs of a kind, named alike, and so picked for together.
    cx.add_display(size(px(1920.), px(1080.)));
    cx.add_display(size(px(1920.), px(1080.)));
    cx.update(|_, cx| {
        let mut connected = displays::list(cx);
        for display in &mut connected[1..] {
            display.name = "LG TV".into();
        }
        displays::remember(connected, cx);
        let speakers = DeviceInfo {
            id: "tv".into(),
            name: "LG TV".into(),
            bluetooth: false,
            built_in_speakers: false,
        };
        AudioEngine::set_devices(vec![speakers], cx);
        Settings::update(cx, false, |s| {
            s.display_speakers = BTreeMap::from([
                ("Projector".to_owned(), DisplaySpeakers::Always),
                ("Old TV".to_owned(), DisplaySpeakers::Default),
            ]);
        });
    });
    let mut settings = open_settings(&mut cx);
    let picked = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| cx.global::<Settings>().display_speakers.clone())
    };
    let rows = |cx: &mut VisualTestContext| {
        ["display-speakers-2-Default", "display-speakers-3-Default"].map(|row| shows(cx, row))
    };
    click(&mut settings, "pane-Audio");
    testing::scroll_to(&mut settings, "display-speakers-2-Always");
    // The window's display, the TVs', and one set that isn't connected, but
    // not one on Default.
    let hints: Vec<String> = painted(&mut settings)
        .into_iter()
        .map(|(text, _)| text.to_string())
        .collect();
    for hint in [
        "No speakers of its own.",
        "Its speakers: LG TV.",
        "Not connected.",
    ] {
        assert!(hints.iter().any(|text| text == hint), "{hint}");
    }
    assert_eq!(rows(&mut settings), [true, false]);

    click(&mut settings, "display-speakers-1-Never");
    let never = ("LG TV".to_owned(), DisplaySpeakers::Never);
    let always = ("Projector".to_owned(), DisplaySpeakers::Always);
    let old = ("Old TV".to_owned(), DisplaySpeakers::Default);
    assert_eq!(
        picked(&mut settings),
        BTreeMap::from([never.clone(), always, old.clone()])
    );
    assert_eq!(rows(&mut settings), [true, false], "listed once");
    // Back to Default, not kept, and so no longer listed if unplugged.
    click(&mut settings, "display-speakers-2-Default");
    assert_eq!(picked(&mut settings), BTreeMap::from([never, old.clone()]));
    assert_eq!(rows(&mut settings), [false, false]);
    click(&mut settings, "display-speakers-1-Default");
    assert_eq!(picked(&mut settings), BTreeMap::from([old]));
    assert!(
        shows(&mut settings, "display-speakers-1-Default"),
        "the TVs', listed still"
    );
}
