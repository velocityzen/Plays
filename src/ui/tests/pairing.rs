use std::sync::Arc;

use gpui::TestAppContext;

use super::*;
use crate::ui::testing;

/// Pairs with any PIN.
struct Takes;

impl Pairing for Takes {
    fn finish(self: Box<Self>, _: &str) -> Result<(), Error> {
        Ok(())
    }
}

/// A device's name, which whoever runs it picks, can have a NUL, which a
/// thread's name can't: it's paired with all the same.
#[gpui::test]
fn a_device_whose_name_has_a_nul_is_paired_with(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let start: StartPairing = Arc::new(|| Ok(Box::new(Takes)));
    let dialog = cx.update(|_, cx| cx.new(|cx| PairingDialog::new("TV\0".into(), start, cx)));
    let step =
        |cx: &mut TestAppContext| dialog.read_with(cx, |dialog, _| dialog.going.lock().clone());
    let shown = testing::wait_until(&mut cx, |cx| matches!(step(cx), Step::Showing { .. }));
    assert!(shown, "{:?}", step(&mut cx));
    dialog
        .read_with(&cx, |dialog, _| dialog.pins.send("1234".into()))
        .unwrap();
    let paired = testing::wait_until(&mut cx, |cx| step(cx) == Step::Paired);
    assert!(paired, "{:?}", step(&mut cx));
}
