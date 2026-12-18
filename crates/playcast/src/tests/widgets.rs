use gpui::{Keystroke, Modifiers, TestAppContext};

use super::*;

/// A key held with a command types nothing, though it has the key's
/// character, as Linux gives it with Super; a key alone types it.
#[gpui::test]
fn a_key_with_a_command_types_nothing(cx: &mut TestAppContext) {
    let window = cx.add_window(|window, cx| TextField::new("ab", "", false, window, cx));
    window
        .update(cx, |field, window, cx| {
            window.focus(&field.focus_handle(cx));
            window.refresh();
        })
        .unwrap();
    cx.run_until_parked();
    let key = |modifiers: Modifiers| Keystroke {
        modifiers,
        key: "v".into(),
        key_char: Some("v".into()),
    };
    for modifiers in [
        Modifiers {
            platform: true,
            ..Modifiers::none()
        },
        Modifiers::control(),
        Modifiers {
            function: true,
            ..Modifiers::none()
        },
    ] {
        cx.dispatch_keystroke(window.into(), key(modifiers));
    }
    let text = |cx: &mut TestAppContext| {
        window
            .update(cx, |field, _, _| field.text().to_owned())
            .unwrap()
    };
    assert_eq!(text(cx), "ab");
    cx.dispatch_keystroke(window.into(), key(Modifiers::none()));
    assert_eq!(text(cx), "abv");
}
