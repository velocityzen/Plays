use gpui::TestAppContext;

use super::*;
use crate::api::socket::tests::allow_control;
use crate::testing;

/// The text of `resources/macos/Plays.sdef`.
pub(super) const DICTIONARY: &str = include_str!("../../../resources/macos/Plays.sdef");

/// Returns the attribute `name` of a tag of the dictionary, such as
/// `property name="label" code="pLbl"`.
pub(super) fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = tag.split_once(&format!(" {name}=\""))?;
    rest.split_once('"').map(|(value, _)| value)
}

/// Lets the calls of macOS reach the app of this test, on the thread that it
/// runs on.
pub(super) fn answer_calls(cx: &mut TestAppContext) {
    cx.update(|cx| APP.set(Some(cx.to_async())));
}

#[gpui::test]
fn a_call_of_macos_is_refused_in_the_middle_of_an_update(cx: &mut TestAppContext) {
    let nothing = with_app(|_| Ok(1)).unwrap_err();
    assert_eq!(
        nothing.to_string(),
        "Plays is busy: try again",
        "no app yet"
    );
    answer_calls(cx);
    assert_eq!(with_app(|_| Ok(1)), Ok(1));
    let within = cx.update(|_| with_app(|_| Ok(2)));
    assert_eq!(within.unwrap_err(), nothing);
    assert_eq!(with_app(|_| Ok(3)), Ok(3), "taken after it");
}

#[gpui::test]
fn control_is_refused_until_settings_allow_it(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    for allowed in [false, true, false] {
        allow_control(&mut cx, allowed);
        let checked = TestAppContext::update(&cx, |cx| check_allowed(cx));
        let expected = if allowed {
            Ok(())
        } else {
            Err(Error::control_off())
        };
        assert_eq!(checked, expected);
    }
}
