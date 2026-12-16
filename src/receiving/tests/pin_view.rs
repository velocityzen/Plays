use gpui::{TestAppContext, VisualTestContext};

use crate::receiving::Receiving;
use crate::receiving::tests::{app, at, meanwhile, pin_shown};
use crate::testing::{click, shows, wait_until};

#[gpui::test]
fn the_pin_shows_and_cancel_turns_the_pairing_down(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let at = at(&mut cx);
    let pairing = meanwhile(&mut cx, move || peers::pair(&[at])).unwrap();
    let pin = pin_shown(&mut cx);
    let window = cx.update(|_, cx| Receiving::pin_window(cx)).unwrap();
    let mut shown = VisualTestContext::from_window(window.into(), &cx);
    shown.run_until_parked();
    assert!(shows(&mut shown, "receiving-pin"));

    click(&mut shown, "receiving-pin-cancel");
    assert!(meanwhile(&mut cx, move || pairing.finish(&pin)).is_err());
    wait_until(&mut cx, |cx| {
        cx.update(|cx| Receiving::pin_window(cx).is_none())
    });
    assert!(!cx.update(|_, cx| cx.windows().contains(&window.into())));
    assert!(cx.update(|_, cx| Receiving::paired(cx)).is_empty());
}
