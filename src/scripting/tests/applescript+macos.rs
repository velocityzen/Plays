use std::ptr;

use gpui::{TestAppContext, VisualTestContext};
use objc2::rc::autoreleasepool;
use objc2::sel;
use objc2_foundation::NSNumber;

use super::*;
use crate::api::socket::tests::allow_control;
use crate::scripting::tests::answer_calls;
use crate::testing::{self, fixture};

/// Starts Plays with one file, for the calls of Cocoa, and returns the object
/// that stands for its block.
fn start(cx: &mut TestAppContext) -> (VisualTestContext, Retained<ScriptObject>) {
    let (window, mut cx) = testing::start(cx);
    register();
    allow_control(&mut cx, true);
    answer_calls(&mut cx);
    window
        .update(&mut cx, |window, _, cx| {
            window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        TestAppContext::update(cx, |cx| {
            let blocks = window.read(cx).unwrap().all_blocks();
            blocks.len() == 1 && blocks[0].read(cx).player().is_known()
        })
    });
    let got = TestAppContext::update(&cx, |cx| Subject::App.get("playsBlocks", cx)).unwrap();
    let Got::Blocks(ids) = got else {
        panic!("{got:?}");
    };
    (cx, stand_in::<ScriptBlock>(&ids[0]))
}

fn value(object: &AnyObject, key: &str) -> Option<Retained<AnyObject>> {
    // SAFETY: the types are those of `NSKeyValueCoding`.
    unsafe { msg_send![object, valueForKey: &*NSString::from_str(key)] }
}

fn set_value(object: &AnyObject, key: &str, value: &AnyObject) {
    // SAFETY: as for the getter.
    unsafe { msg_send![object, setValue: value, forKey: &*NSString::from_str(key)] }
}

#[test]
fn the_setter_of_a_property_has_the_name_that_cocoa_looks_for() {
    assert_eq!(setter("playsFullScreen"), "setPlaysFullScreen:");
    assert_eq!(setter("x"), "setX:");
}

#[test]
fn the_app_has_a_getter_for_each_property_and_a_setter_for_those_that_have_one() {
    register();
    // Twice, as a method that is there already stays.
    register();
    let responds = |name: &str| {
        let name = std::ffi::CString::new(name).unwrap();
        NSApplication::class().responds_to(Sel::register(&name))
    };
    for (key, settable) in app_keys() {
        assert!(responds(key), "{key}");
        assert_eq!(responds(&setter(key)), settable, "{key}");
    }
}

#[test]
fn a_verb_reaches_a_window_and_a_block_and_the_classes_have_their_names() {
    for (class, name) in [
        (ScriptWindow::class(), c"PlaysScriptWindow"),
        (ScriptBlock::class(), c"PlaysScriptBlock"),
    ] {
        assert_eq!(class.name(), name);
        assert!(class.responds_to(sel!(playsRun:)));
        assert!(
            ptr::eq(AnyClass::get(name).unwrap(), class),
            "found by its name"
        );
    }
    assert_eq!(ScriptCommand::class().name(), c"PlaysScriptCommand");
}

#[gpui::test]
fn cocoa_reads_and_sets_a_property_by_its_key(cx: &mut TestAppContext) {
    let (_cx, block) = start(cx);
    assert_eq!(
        from_object(value(&block, "playsName").as_deref()),
        "clip.mp4"
    );
    let url = value(&block, "playsFile").unwrap().downcast::<NSURL>();
    let path = url.unwrap().path().unwrap().to_string();
    assert_eq!(path, fixture("clip.mp4").to_str().unwrap());
    set_value(&block, "playsVolume", &NSNumber::numberWithInt(35));
    assert_eq!(from_object(value(&block, "playsVolume").as_deref()), 35);
    assert!(value(&block, "playsURL").is_none(), "missing value");
}

/// A value that the command refuses changes nothing, and macOS goes on.
#[gpui::test]
fn a_block_that_is_gone_or_control_that_is_off_gives_nothing(cx: &mut TestAppContext) {
    let (mut cx, block) = start(cx);
    set_value(&block, "playsVolume", &NSNumber::numberWithInt(35));
    set_value(&block, "playsVolume", &NSNumber::numberWithInt(900));
    assert_eq!(from_object(value(&block, "playsVolume").as_deref()), 35);
    let gone = stand_in::<ScriptBlock>("00000000");
    assert!(value(&gone, "playsVolume").is_none());
    allow_control(&mut cx, false);
    assert!(value(&block, "playsVolume").is_none());
}

#[test]
fn the_error_of_a_command_reaches_its_script() {
    autoreleasepool(|_| {
        let command = NSScriptCommand::new();
        let failed = answered(Err(Error::failed("no picture yet")), &command);
        assert!(failed.is_none());
        assert_eq!(command.scriptErrorNumber(), FAILED);
        let said = command.scriptErrorString().unwrap().to_string();
        assert_eq!(said, "no picture yet");
        report(&Error::control_off(), &command);
        assert_eq!(command.scriptErrorNumber(), NOT_ALLOWED);

        let command = NSScriptCommand::new();
        assert!(answered(Ok(Value::Null), &command).is_none());
        assert!(answered(Ok(Value::from(3)), &command).is_some());
        assert_eq!(command.scriptErrorNumber(), 0);
    });
}
