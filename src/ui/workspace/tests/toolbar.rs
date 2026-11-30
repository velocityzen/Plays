use gpui::{Decorations, TestAppContext, Tiling};

use crate::ui::testing::{self, click, find, fixture, painted, shows};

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

#[gpui::test]
fn with_nothing_open_it_says_nothing_and_with_a_file_how_many(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let said = |cx: &mut _| {
        let area = find(cx, "drag-area");
        painted(cx)
            .into_iter()
            .filter(|(_, at)| area.contains(&at.center()))
            .map(|(text, _)| text.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(said(&mut cx), Vec::<String>::new(), "nothing");

    window
        .update(&mut cx, |workspace, _, cx| {
            workspace.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    let one = testing::wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |workspace, _| workspace.players().len() == 1)
            .unwrap()
    });
    assert!(one, "it opens");
    assert_eq!(said(&mut cx), ["1 file"]);
}
