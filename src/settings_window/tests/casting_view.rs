use std::sync::Arc;

use super::*;
use crate::cast::pairings::Said;

fn device(kind: Protocol, id: &str, name: &str, shows: Shows) -> Device {
    Device {
        kind,
        id: id.into(),
        name: name.into(),
        shows,
        address: (std::net::Ipv4Addr::LOCALHOST, 0).into(),
    }
}

fn output(id: &str, name: &str) -> DeviceInfo {
    DeviceInfo {
        id: id.into(),
        name: name.into(),
        bluetooth: false,
        built_in_speakers: false,
    }
}

fn listed(found: &[Found]) -> Vec<(&str, Protocol, Shows)> {
    found
        .iter()
        .map(|device| (device.name.as_str(), device.kind, device.shows))
        .collect()
}

#[test]
fn a_device_found_by_two_protocols_is_listed_with_each() {
    let devices = [
        device(Protocol::AirPlay, "tv", "Beamer", Shows::Video),
        device(Protocol::Dlna, "uuid-1", "Phantom", Shows::Sound),
    ];
    // This computer's speakers, the Phantom over AirPlay, and the Apple
    // TV, which plays sound too.
    let outputs = [
        output("BuiltInSpeakerDevice", "MacBook Pro Speakers"),
        output("airplay:ph", "Phantom"),
        output("airplay:tv", "Beamer"),
    ];
    assert_eq!(
        listed(&found_devices(&devices, &outputs, true)),
        [
            ("Beamer", Protocol::AirPlay, Shows::Video),
            ("Phantom", Protocol::AirPlay, Shows::Sound),
            ("Phantom", Protocol::Dlna, Shows::Sound),
        ]
    );
    assert_eq!(
        listed(&found_devices(&devices, &outputs, false)),
        [
            ("Beamer", Protocol::AirPlay, Shows::Video),
            ("Phantom", Protocol::Dlna, Shows::Sound),
        ],
        "AirPlay's speakers, while AirPlay looks"
    );
}

#[test]
fn devices_found_say_what_they_show() {
    assert_eq!(shows(Shows::Video), "Video");
    assert_eq!(shows(Shows::Sound), "Audio only");
    assert_eq!(shows(Shows::Music), "Music only");
}

/// Those paired with are listed by name, one given its password as one
/// that showed its PIN, and a Roon Server among them.
#[gpui::test]
fn those_paired_with_are_listed_by_name(cx: &mut gpui::TestAppContext) {
    use ::airplay::fake::{FakeReceiver, Kind};
    use ::airplay::{Credentials, PinPairing};

    let (_, mut cx) = crate::testing::start(cx);
    let tv = FakeReceiver::start(Kind::Tv { pin: "1234" });
    let credentials = PinPairing::start(&tv.device())
        .and_then(|pairing| pairing.finish("1234"))
        .expect("paired with the fake");
    let pairings = cx.update(|_, cx| Arc::clone(&cx.global::<AppPairings>().0));
    pairings.keep("TV1", "Den", Said::default(), &credentials);
    pairings.keep(
        "TV2",
        "Bedroom",
        Said::default(),
        &Credentials::password("aaa"),
    );
    let servers = cx.update(|_, cx| Arc::clone(&cx.global::<AppRoonServers>().0));
    servers.keep("id", "Core", "token");
    let settings = crate::testing::open_settings(&mut cx);
    let view = settings
        .windows()
        .into_iter()
        .find_map(|window| window.downcast::<SettingsView>())
        .expect("a Settings window");
    let mut settings = settings;
    let rows = view
        .update(&mut settings, |_, _, cx| {
            paired(cx)
                .into_iter()
                .map(|row| row.text.iter().map(ToString::to_string).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        })
        .unwrap();
    assert_eq!(
        rows,
        [["Bedroom", "AirPlay"], ["Core", "Roon"], ["Den", "AirPlay"]]
    );
}

#[gpui::test]
fn drawing_text_subtitles_into_cast_video_is_switched_here(cx: &mut gpui::TestAppContext) {
    use crate::testing::{self, click};
    let (_, mut cx) = testing::start(cx);
    let mut settings = testing::open_settings(&mut cx);
    // Tall enough for the pane's last group.
    settings.simulate_resize(gpui::size(gpui::px(720.), gpui::px(2000.)));
    let drawn = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            cx.global::<crate::settings::Settings>()
                .casting
                .draw_text_subtitles
        })
    };
    click(&mut settings, "pane-Casting");
    assert!(!drawn(&mut settings), "only where it's re-encoded anyway");
    click(&mut settings, "draw-text-subtitles");
    assert!(drawn(&mut settings));
    click(&mut settings, "draw-text-subtitles");
    assert!(!drawn(&mut settings));
}

#[test]
fn other_plays_found_are_left_to_their_own_pane() {
    let devices = [
        device(Protocol::Plays, "0123456789abcdef", "Den", Shows::Video),
        device(Protocol::Dlna, "uuid-1", "Phantom", Shows::Sound),
    ];
    assert_eq!(
        listed(&found_devices(&devices, &[], true)),
        [("Phantom", Protocol::Dlna, Shows::Sound)]
    );
}
