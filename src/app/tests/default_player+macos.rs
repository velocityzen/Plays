use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyClass;
use objc2_foundation::NSString;

use super::super::macos::{self, BUNDLE_ID};
use super::format;

#[test]
fn an_extension_has_its_type_on_this_mac() {
    assert_eq!(macos::type_of("mp4").as_deref(), Some("public.mpeg-4"));
    assert_eq!(macos::type_of("mp3").as_deref(), Some("public.mp3"));
    assert_eq!(
        macos::type_of("plays-no-such-extension"),
        None,
        "not a made-up dyn. one"
    );
}

#[test]
fn a_format_has_an_app_or_none_and_tests_arent_plays_app() {
    let opener = macos::opener(format("mp4"));
    assert_eq!(opener.format, format("mp4"));
    assert_eq!(opener.plays, opener.app.as_deref() == Some("Plays"));
    let cant = macos::unavailable_reason().expect("a test isn't Plays.app");
    assert!(cant.contains("script/bundle-macos"), "{cant}");
}

#[test]
fn the_bundle_identifier_is_info_plists() {
    let plist = include_str!("../../../resources/macos/Info.plist");
    let id = format!("<key>CFBundleIdentifier</key>\n\t<string>{BUNDLE_ID}</string>");
    assert!(plist.contains(&id), "Info.plist names another");
}

#[test]
fn a_type_is_found_by_its_identifier() {
    // macOS 11's, which every Mac that runs the tests has.
    let types = AnyClass::get(c"UTType").expect("UTType");
    let mp4 = macos::content_type(types, "public.mpeg-4").expect("MPEG-4's type");
    // SAFETY: a UTType's own, a string.
    let id: Retained<NSString> = unsafe { msg_send![&mp4, identifier] };
    assert_eq!(id.to_string(), "public.mpeg-4");
}
