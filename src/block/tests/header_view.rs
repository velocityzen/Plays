//! The header's buttons, over blocks in a window of the test's own.

use gpui::{TestAppContext, VisualTestContext};

use crate::testing::{self, fixture};

#[gpui::test]
fn each_button_says_what_it_does_and_its_keys(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let clip = fixture("clip.mp4");
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![clip.clone(), clip], cx)
        })
        .unwrap();
    let started = testing::wait_until(&mut cx, |cx| testing::all_started(window, 2, cx));
    assert!(started, "they open");

    let (close, zoom) = if cfg!(target_os = "macos") {
        ("⌘W", "⇧⌘↩")
    } else {
        ("Ctrl+W", "Ctrl+Shift+Enter")
    };
    let says = |cx: &mut VisualTestContext, button| testing::tooltip(cx, button);
    assert_eq!(says(&mut cx, "close"), ["Close Block", close]);
    assert_eq!(says(&mut cx, "pop-out"), ["Move Block to New Window"]);
    assert_eq!(says(&mut cx, "maximize"), ["Maximize Block", zoom]);

    testing::click(&mut cx, "maximize");
    assert_eq!(
        says(&mut cx, "maximize"),
        ["Restore Block", zoom],
        "maximized, the same keys give back what it took"
    );
}
