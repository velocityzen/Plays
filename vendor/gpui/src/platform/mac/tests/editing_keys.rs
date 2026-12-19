//! A text view's text is set on the main thread alone, which tests run off:
//! these send editing keys to text views that note what they're sent, and
//! hold none.

use std::sync::Mutex;
use std::sync::OnceLock;

use cocoa::foundation::NSPoint;
use objc::declare::ClassDecl;
use objc::runtime::{Class, Object, Sel};

use super::*;
use crate::platform::mac::alone::alone;

const COMMAND: NSEventModifierFlags = NSEventModifierFlags::NSCommandKeyMask;

/// The editing commands each recording text view was sent, in order.
static SENT: Mutex<Vec<(usize, &'static str)>> = Mutex::new(Vec::new());

/// A text view noting the editing commands it's sent, doing none: so
/// copying, pasting and cutting touch no pasteboard.
fn recording() -> id {
    static CLASS: OnceLock<&'static Class> = OnceLock::new();
    let class = CLASS.get_or_init(|| {
        fn note(view: &Object, command: &'static str) {
            let view = view as *const Object as usize;
            SENT.lock().unwrap().push((view, command));
        }
        extern "C" fn select_all(view: &Object, _: Sel, _: id) {
            note(view, "selectAll:");
        }
        extern "C" fn copy(view: &Object, _: Sel, _: id) {
            note(view, "copy:");
        }
        extern "C" fn paste(view: &Object, _: Sel, _: id) {
            note(view, "paste:");
        }
        extern "C" fn cut(view: &Object, _: Sel, _: id) {
            note(view, "cut:");
        }
        let mut decl = ClassDecl::new("PlaysRecordingTextView", class!(NSTextView)).unwrap();
        unsafe {
            decl.add_method(
                sel!(selectAll:),
                select_all as extern "C" fn(&Object, Sel, id),
            );
            decl.add_method(sel!(copy:), copy as extern "C" fn(&Object, Sel, id));
            decl.add_method(sel!(paste:), paste as extern "C" fn(&Object, Sel, id));
            decl.add_method(sel!(cut:), cut as extern "C" fn(&Object, Sel, id));
        }
        decl.register()
    });
    unsafe {
        let view: id = msg_send![*class, alloc];
        msg_send![view, init]
    }
}

/// The editing commands `view` was sent.
fn sent(view: id) -> Vec<&'static str> {
    let view = view as usize;
    let sent = SENT.lock().unwrap();
    sent.iter()
        .filter(|(to, _)| *to == view)
        .map(|(_, command)| *command)
        .collect()
}

/// `characters` typed with `modifiers` held, pressed or let go of.
unsafe fn key(kind: NSEventType, characters: &str, modifiers: NSEventModifierFlags) -> id {
    unsafe {
        let characters = cocoa::foundation::NSString::alloc(nil).init_str(characters);
        msg_send![class!(NSEvent),
            keyEventWithType: kind
            location: NSPoint::new(0., 0.)
            modifierFlags: modifiers
            timestamp: 0.0f64
            windowNumber: 0isize
            context: nil
            characters: characters
            charactersIgnoringModifiers: characters
            isARepeat: NO
            keyCode: 0u16]
    }
}

#[test]
fn the_editing_keys_are_a_c_v_and_x_with_command_alone() {
    assert_eq!(Editing::of("a", COMMAND), Some(Editing::SelectAll));
    assert_eq!(Editing::of("c", COMMAND), Some(Editing::Copy));
    assert_eq!(Editing::of("v", COMMAND), Some(Editing::Paste));
    assert_eq!(Editing::of("x", COMMAND), Some(Editing::Cut));
    // Typed in capitals, Caps Lock on.
    let caps = COMMAND | NSEventModifierFlags::NSAlphaShiftKeyMask;
    assert_eq!(Editing::of("A", caps), Some(Editing::SelectAll));

    // Another modifier with it, as Shift-Cmd-V, or none: other keys.
    for modifiers in [
        COMMAND | NSEventModifierFlags::NSShiftKeyMask,
        COMMAND | NSEventModifierFlags::NSAlternateKeyMask,
        COMMAND | NSEventModifierFlags::NSControlKeyMask,
        NSEventModifierFlags::NSControlKeyMask,
        NSEventModifierFlags::empty(),
    ] {
        assert_eq!(Editing::of("v", modifiers), None, "{modifiers:?}");
    }
    for characters in ["b", "z", "", "av"] {
        assert_eq!(Editing::of(characters, COMMAND), None, "{characters:?}");
    }
}

#[test]
fn an_editing_key_is_done_in_the_text_view_that_has_the_keys() {
    if !alone(
        module_path!(),
        "an_editing_key_is_done_in_the_text_view_that_has_the_keys",
    ) {
        return;
    }
    unsafe {
        let text = recording();
        for characters in ["a", "c", "v", "x"] {
            let event = key(NSEventType::NSKeyDown, characters, COMMAND);
            assert!(done(event, || text), "{characters}");
        }
        assert_eq!(sent(text), ["selectAll:", "copy:", "paste:", "cut:"]);
    }
}

#[test]
fn any_other_key_or_view_is_left_alone() {
    if !alone(module_path!(), "any_other_key_or_view_is_left_alone") {
        return;
    }
    unsafe {
        let text = recording();
        // Let go of, typed alone, or another key: the event goes on.
        for event in [
            key(NSEventType::NSKeyUp, "a", COMMAND),
            key(NSEventType::NSKeyDown, "a", NSEventModifierFlags::empty()),
            key(
                NSEventType::NSKeyDown,
                "a",
                COMMAND | NSEventModifierFlags::NSShiftKeyMask,
            ),
            key(NSEventType::NSKeyDown, "b", COMMAND),
            nil,
        ] {
            assert!(!done(event, || text));
        }
        assert!(sent(text).is_empty(), "{:?}", sent(text));

        // In a view that isn't a text view, as a Plays window's, or none.
        let view: id = msg_send![class!(NSView), alloc];
        let view: id = msg_send![view, init];
        assert!(!done(key(NSEventType::NSKeyDown, "a", COMMAND), || view));
        assert!(!done(key(NSEventType::NSKeyDown, "a", COMMAND), || nil));
        // The view is asked for only for an editing key.
        let asked = std::cell::Cell::new(false);
        let event = key(NSEventType::NSKeyDown, "b", COMMAND);
        assert!(!done(event, || {
            asked.set(true);
            text
        }));
        assert!(!asked.get());
    }
}
