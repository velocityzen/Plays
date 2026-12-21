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
        assert_eq!(old, Kind::OldTv(access));
        for device in [Device::AppleTv4k, Device::AppleTvHd, Device::AirPlayTv] {
            let receiver = airplay(device).receiver(sign_in);
            assert_eq!(receiver, Kind::Tv(access), "{device:?}");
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
            "\"plays\""
        ]
    );
    for sign_in in SignIn::ALL {
        let kept = serde_json::to_string(&sign_in).unwrap();
        assert_eq!(serde_json::from_str::<SignIn>(&kept).unwrap(), sign_in);
    }
}

/// Each AirPlay device is one, and says the features it has: an Apple TV
/// 4K and HD the same, the others their own. A Plays is none.
#[test]
fn every_device_but_a_plays_is_an_airplay_device() {
    for device in Device::AIRPLAY {
        assert_eq!(airplay(device).model(), device.model(), "{device:?}");
    }
    assert_eq!(Device::Plays.airplay(), None);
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
