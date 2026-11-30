use gpui::{Context, Render, TestAppContext, Tiling, VisualTestContext};

use super::*;
use crate::app;
use crate::ui::testing::{click, find, shows};

/// A window with nothing in it but its title bar.
struct Titled(Controls);

impl Render for Titled {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        div()
            .size_full()
            .children(title_bar(Some("Title".into()), self.0, window, &theme))
    }
}

/// A window with a title bar whose buttons are `controls`, drawn.
fn open(controls: Controls, cx: &mut TestAppContext) -> VisualTestContext {
    cx.update(app::set_up_for_tests);
    let window = cx.add_window(|_, _| Titled(controls));
    let cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx
}

/// The app draws the window's decorations from now on.
fn decorated(cx: &mut VisualTestContext) {
    cx.simulate_decorations(Decorations::Client {
        tiling: Tiling::default(),
    });
    cx.run_until_parked();
}

const BUTTONS: [&str; 3] = ["minimize-window", "zoom-window", "close-window"];

#[gpui::test]
fn where_the_system_draws_the_decorations_there_is_none(cx: &mut TestAppContext) {
    let mut cx = open(Controls::ALL, cx);
    assert!(!shows(&mut cx, "title-bar"));
    for button in BUTTONS {
        assert!(!shows(&mut cx, button), "{button}");
    }
}

#[gpui::test]
fn dragging_it_moves_the_window_and_its_buttons_do_what_they_show(cx: &mut TestAppContext) {
    let mut cx = open(Controls::ALL, cx);
    decorated(&mut cx);
    let bar = find(&mut cx, "title-bar");
    assert_eq!(bar.size.height, TOOLBAR_HEIGHT);
    // The buttons follow the title, in order, on the bar's right.
    let mut left = bar.right();
    for button in BUTTONS {
        let at = find(&mut cx, button);
        assert!(at.left() >= left, "{button} after what's before it");
        assert!(
            at.top() >= bar.top() && at.bottom() <= bar.bottom(),
            "{button}"
        );
        left = at.right();
    }

    click(&mut cx, "title-bar");
    assert_eq!(cx.moves(), 1);
    click(&mut cx, "minimize-window");
    assert!(cx.is_minimized());
    click(&mut cx, "zoom-window");
    assert!(cx.update(|window, _| window.is_maximized()));
    click(&mut cx, "zoom-window");
    assert!(!cx.update(|window, _| window.is_maximized()));
    assert_eq!(cx.moves(), 1, "the buttons don't move it");

    click(&mut cx, "close-window");
    assert!(cx.windows().is_empty(), "closed");
}

#[gpui::test]
fn a_window_that_neither_resizes_nor_minimizes_has_close_alone(cx: &mut TestAppContext) {
    let mut cx = open(Controls::CLOSE_ONLY, cx);
    decorated(&mut cx);
    assert!(shows(&mut cx, "title-bar"));
    assert!(!shows(&mut cx, "minimize-window"));
    assert!(!shows(&mut cx, "zoom-window"));
    click(&mut cx, "close-window");
    assert!(cx.windows().is_empty(), "closed");
}

#[gpui::test]
fn a_window_that_minimizes_but_doesnt_resize_has_no_maximize(cx: &mut TestAppContext) {
    let controls = Controls {
        minimize: true,
        maximize: false,
    };
    let mut cx = open(controls, cx);
    decorated(&mut cx);
    assert!(shows(&mut cx, "minimize-window"));
    assert!(!shows(&mut cx, "zoom-window"));
    assert!(shows(&mut cx, "close-window"));
}
