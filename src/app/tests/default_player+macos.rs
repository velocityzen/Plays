use super::super::mac::{self, BUNDLE_ID};
use super::format;

#[test]
fn an_extension_has_its_type_on_this_mac() {
    assert_eq!(mac::type_of("mp4").as_deref(), Some("public.mpeg-4"));
    assert_eq!(mac::type_of("mp3").as_deref(), Some("public.mp3"));
    assert_eq!(
        mac::type_of("plays-no-such-extension"),
        None,
        "not a made-up dyn. one"
    );
}

#[test]
fn a_format_has_an_app_or_none_and_tests_arent_plays_app() {
    let opener = mac::opener(format("mp4"));
    assert_eq!(opener.format, format("mp4"));
    assert_eq!(opener.plays, opener.app.as_deref() == Some("Plays"));
    let cant = mac::cant().expect("a test isn't Plays.app");
    assert!(cant.contains("script/bundle-macos"), "{cant}");
}

#[test]
fn the_bundle_identifier_is_info_plists() {
    let plist = include_str!("../../../resources/macos/Info.plist");
    let id = format!("<key>CFBundleIdentifier</key>\n\t<string>{BUNDLE_ID}</string>");
    assert!(plist.contains(&id), "Info.plist names another");
}
