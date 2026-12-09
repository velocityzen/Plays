//! The open and save dialogs floating along with the player windows.

use gpui::{TestAppContext, VisualTestContext};

use crate::api::Run;
use crate::player_window::tests::open;
use crate::testing::{self, click, press, wait_until};

/// Whether open and save dialogs float above other apps' windows.
fn dialogs_float(cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.prompts_on_top()
}

#[gpui::test]
fn dialogs_float_while_the_player_windows_do(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], true);
    assert!(!dialogs_float(&mut cx), "not unless the windows float");

    cx.dispatch_action(Run::command("window.float_on_top_while_playing.toggle"));
    assert!(
        cx.update(|window, _| window.is_on_top()),
        "the window floats"
    );
    assert!(dialogs_float(&mut cx), "playing, they float with it");

    click(&mut cx, "block-0");
    press(&mut cx, "space");
    let paused = wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, cx| {
                !player_window.blocks[0].read(cx).player().is_playing()
            })
            .unwrap()
    });
    assert!(paused);
    assert!(!dialogs_float(&mut cx), "paused, they come down with it");

    cx.dispatch_action(Run::command("window.float_on_top.toggle"));
    assert!(dialogs_float(&mut cx), "floating always, though paused");
    cx.dispatch_action(Run::command("window.float_on_top.toggle"));
    assert!(!dialogs_float(&mut cx), "and not once it stops");
}
