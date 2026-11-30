use gpui::{Decorations, TestAppContext, Tiling};

use crate::ui::testing::{self, click, find, shows};

const BUTTONS: [&str; 3] = ["minimize-window", "zoom-window", "close-window"];

#[gpui::test]
fn where_the_app_draws_the_decorations_the_toolbar_is_the_title_bar(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    click(&mut cx, "drag-area");
    assert_eq!(cx.moves(), 0, "the system's title bar moves it");
    for button in BUTTONS {
        assert!(!shows(&mut cx, button), "{button}");
    }

    cx.simulate_decorations(Decorations::Client {
        tiling: Tiling::default(),
    });
    cx.run_until_parked();
    click(&mut cx, "drag-area");
    assert_eq!(cx.moves(), 1);
    // Past Settings, at the toolbar's end.
    let mut left = find(&mut cx, "settings").right();
    for button in BUTTONS {
        let at = find(&mut cx, button);
        assert!(at.left() >= left, "{button} after what's before it");
        left = at.right();
    }
    click(&mut cx, "minimize-window");
    assert!(cx.is_minimized());
    click(&mut cx, "zoom-window");
    assert!(cx.update(|window, _| window.is_maximized()));
    assert_eq!(cx.moves(), 1, "the buttons don't move it");

    click(&mut cx, "close-window");
    assert!(
        window.update(&mut cx, |_, _, _| ()).is_err(),
        "the window and its files closed"
    );
}
