use airplay::{Hdr, Screen};

use super::*;

/// The AirPlay device `device` is.
fn airplay(device: Device) -> AirPlayDevice {
    device.airplay().expect("an AirPlay device")
}

/// A TV with AirPlay built in says it shows 4K with HDR, as Plays reads
/// it, which fills the picture to that shape; an Apple TV says nothing.
#[test]
fn a_tv_with_airplay_built_in_says_what_its_screen_shows() {
    let info = airplay(Device::AirPlayTv).info().unwrap();
    let screen = Screen::from_info(&info).unwrap();
    assert_eq!(screen.max_size, Some((3840, 2160)));
    assert_eq!(screen.hdr, [Hdr::Hdr10, Hdr::Hlg, Hdr::DolbyVision]);
    for apple_tv in [Device::AppleTv4k, Device::AppleTvHd, Device::AppleTv3] {
        assert_eq!(airplay(apple_tv).info(), None, "{apple_tv:?}");
    }
}

/// An Apple TV 3 is AirPlay 1's, the rest AirPlay 2's, each let in as
/// picked.
#[test]
fn each_device_is_the_receiver_it_acts_as() {
    let access = [
        (SignIn::Pin, Access::Pin),
        (SignIn::Password, Access::Password),
        (SignIn::Open, Access::Open),
    ];
    for (sign_in, access) in access {
        let old = airplay(Device::AppleTv3).receiver(sign_in);
        assert_eq!(old, Receiving::OldTv(access));
        for device in [Device::AppleTv4k, Device::AppleTvHd, Device::AirPlayTv] {
            let receiver = airplay(device).receiver(sign_in);
            assert_eq!(receiver, Receiving::Tv(access), "{device:?}");
        }
    }
}

/// Kept by name, so a menu reordered keeps what was picked.
#[test]
fn devices_and_sign_ins_are_kept_by_name() {
    let names: Vec<String> = Device::ALL
        .iter()
        .map(|device| serde_json::to_string(device).unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "\"apple-tv-4k\"",
            "\"apple-tv-hd\"",
            "\"apple-tv-3\"",
            "\"airplay-tv\"",
            "\"dlna-tv\"",
            "\"dlna-box\"",
            "\"google-tv-streamer\"",
            "\"chromecast-hd\"",
            "\"chromecast\"",
            "\"plays\""
        ]
    );
    for sign_in in SignIn::ALL {
        let kept = serde_json::to_string(&sign_in).unwrap();
        assert_eq!(serde_json::from_str::<SignIn>(&kept).unwrap(), sign_in);
    }
}

/// Each AirPlay device is one, and says the features it has: an Apple TV
/// 4K and HD the same, the others their own. A DLNA renderer, a Google
/// Cast device and a Plays are none.
#[test]
fn an_airplay_device_is_one_and_no_other_is() {
    for device in Device::AIRPLAY {
        assert_eq!(airplay(device).model(), device.model(), "{device:?}");
    }
    for device in Device::ALL {
        let is_airplay = Device::AIRPLAY.contains(&device);
        assert_eq!(device.airplay().is_some(), is_airplay, "{device:?}");
    }
    assert_eq!(
        airplay(Device::AppleTv4k).features(),
        airplay(Device::AppleTvHd).features()
    );
    let features: std::collections::BTreeSet<_> =
        [Device::AppleTv4k, Device::AppleTv3, Device::AirPlayTv]
            .map(|device| airplay(device).features())
            .into();
    assert_eq!(features.len(), 3, "each its own: {features:?}");
}

/// A DLNA TV lists the files it plays, MP4, MPEG-TS and Matroska, with
/// H.264, HEVC, AAC and AC-3 named in them; a set-top box says it plays
/// anything, and names nothing.
#[test]
fn a_renderer_lists_what_it_plays() {
    let listed = |device: DlnaDevice| dlna::Capability::parse_list(&device.plays());
    let tv = listed(DlnaDevice::Tv);
    assert!(tv.iter().all(dlna::Capability::is_http));
    let kinds: std::collections::BTreeSet<_> = tv.iter().map(|it| it.mime.as_str()).collect();
    let files = ["video/mp4", "video/mpeg", "video/x-matroska"];
    assert_eq!(kinds, files.into());
    for file in &files[..2] {
        for video in ["AVC", "HEVC"] {
            for sound in ["AAC", "AC3"] {
                let named = tv.iter().any(|it| {
                    let profile = it.profile.as_deref().unwrap_or_default();
                    it.mime == *file && profile.starts_with(video) && profile.ends_with(sound)
                });
                assert!(named, "{file} with {video} and {sound}");
            }
        }
    }
    let anything = listed(DlnaDevice::Box);
    assert_eq!(anything.len(), 1);
    assert_eq!(
        (anything[0].mime.as_str(), &anything[0].profile),
        ("*", &None)
    );
}

/// A Cast device is one of the models senders know what each plays of.
#[test]
fn a_cast_device_says_the_model_senders_know() {
    let models: Vec<&str> = Device::ALL
        .into_iter()
        .filter(|device| device.kind() == Kind::Chromecast)
        .map(Device::model)
        .collect();
    let known = ["Google TV Streamer", "Chromecast HD", "Chromecast"];
    assert_eq!(models, known);
}
