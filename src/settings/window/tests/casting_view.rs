use super::*;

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
    assert_eq!(shows(Shows::Sound), "Sound only");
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
