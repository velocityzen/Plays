use gpui::{TestAppContext, px, size};

use crate::testing::{self, fixture};

#[gpui::test]
fn the_cast_button_says_nothing_over_its_menu(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    // A second screen to play on, so the button shows.
    cx.add_display(size(px(2560.), px(1440.)));
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    let started = testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    assert!(started, "it opens");
    let view = (window.view())
        .read_with(&cx, |view, _| view.views()[0].clone())
        .unwrap();
    testing::says_nothing_over_its_menu(&mut cx, "cast", "screen-0", &["Play On"], |cx, open| {
        view.update(cx, |view, cx| {
            view.controls.cast_menu.set_open(open, cx);
            cx.notify();
        });
        cx.run_until_parked();
    });
}
