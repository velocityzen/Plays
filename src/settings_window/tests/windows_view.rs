use gpui::{TestAppContext, VisualTestContext};

use super::*;
use crate::settings::BlockFocus;
use crate::testing::{self, click, open_settings};

#[gpui::test]
fn the_block_focus_is_picked(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let focus = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().block_focus);
    click(&mut settings, "pane-Windows");
    let titled = testing::painted(&mut settings)
        .iter()
        .any(|(text, _)| text == "Block focus");
    assert!(titled, "the row titled Block focus");
    assert_eq!(focus(&mut settings), BlockFocus::UnderMouse, "as it was");
    click(&mut settings, "block-focus-Select");
    assert_eq!(focus(&mut settings), BlockFocus::Clicked);
    click(&mut settings, "block-focus-Follow cursor");
    assert_eq!(focus(&mut settings), BlockFocus::UnderMouse);
}

#[gpui::test]
fn marking_the_block_in_front_is_turned_on_and_off(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let marked =
        |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().mark_block_in_front);
    click(&mut settings, "pane-Windows");
    let titled = testing::painted(&mut settings)
        .iter()
        .any(|(text, _)| text == "Mark focused block");
    assert!(titled, "the row titled Mark focused block");
    assert!(!marked(&mut settings), "off till it's turned on");
    testing::scroll_to(&mut settings, "mark-block-in-front");
    click(&mut settings, "mark-block-in-front");
    assert!(marked(&mut settings));
    click(&mut settings, "mark-block-in-front");
    assert!(!marked(&mut settings), "and off again");
}

#[gpui::test]
fn locking_windows_to_their_media_is_turned_on_and_off(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let locked =
        |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().lock_to_media);
    click(&mut settings, "pane-Windows");
    let titled = testing::painted(&mut settings)
        .iter()
        .any(|(text, _)| text == "Lock window to media size");
    assert!(titled, "the row titled Lock window to media size");
    assert!(!locked(&mut settings), "off till it's turned on");
    testing::scroll_to(&mut settings, "lock-to-media");
    click(&mut settings, "lock-to-media");
    assert!(locked(&mut settings));
    click(&mut settings, "lock-to-media");
    assert!(!locked(&mut settings), "and off again");
}

#[gpui::test]
fn bringing_back_windows_at_launch_is_turned_off_and_on(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let on =
        |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().bring_back_windows);
    let says = |cx: &mut VisualTestContext, words: &str| {
        testing::painted(cx).iter().any(|(text, _)| text == words)
    };
    const INSTEAD: &str = "If there are no windows to bring back";
    // Tall enough for every row.
    settings.simulate_resize(gpui::size(gpui::px(720.), gpui::px(4000.)));
    click(&mut settings, "pane-Windows");
    assert!(says(&mut settings, "Bring back windows at launch"));
    assert!(on(&mut settings), "on till it's turned off");
    assert!(says(&mut settings, INSTEAD));
    click(&mut settings, "bring-back-windows");
    assert!(!on(&mut settings));
    assert!(!says(&mut settings, INSTEAD), "an empty one either way");
    click(&mut settings, "bring-back-windows");
    assert!(on(&mut settings), "and on again");
}

#[gpui::test]
fn an_empty_window_at_launch_and_quitting_with_the_last_are_turned_off_and_on(
    cx: &mut TestAppContext,
) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let on = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let s = cx.global::<Settings>();
            (s.empty_window_at_launch, s.quit_with_last_window)
        })
    };
    click(&mut settings, "pane-Windows");
    testing::scroll_to(&mut settings, "quit-with-last-window");
    assert_eq!(on(&mut settings), (true, true), "as it was");
    click(&mut settings, "empty-window-at-launch");
    assert_eq!(on(&mut settings), (false, true));
    click(&mut settings, "quit-with-last-window");
    assert_eq!(on(&mut settings), (false, false));
    click(&mut settings, "empty-window-at-launch");
    click(&mut settings, "quit-with-last-window");
    assert_eq!(on(&mut settings), (true, true));
}

/// The icon in the menu bar is offered only where Plays keeps running with
/// no window open, and leaving the Dock only with the icon. Both are kept
/// for when they're offered again.
#[cfg(target_os = "macos")]
#[gpui::test]
fn the_menu_bar_icon_and_hiding_from_the_dock_are_offered_as_they_apply(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let offered = |cx: &mut VisualTestContext| {
        ["menu-bar-icon", "hide-from-dock"].map(|row| testing::shows(cx, row))
    };
    // Tall enough for every row.
    settings.simulate_resize(gpui::size(gpui::px(720.), gpui::px(4000.)));
    click(&mut settings, "pane-Windows");
    assert_eq!(offered(&mut settings), [false, false]);
    click(&mut settings, "quit-with-last-window");
    assert_eq!(offered(&mut settings), [true, false]);
    click(&mut settings, "menu-bar-icon");
    assert_eq!(offered(&mut settings), [true, true]);
    click(&mut settings, "hide-from-dock");
    let leaves = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let s = cx.global::<Settings>();
            (s.in_menu_bar(), s.leaves_dock())
        })
    };
    assert_eq!(leaves(&mut settings), (true, true));

    click(&mut settings, "quit-with-last-window");
    assert_eq!(offered(&mut settings), [false, false]);
    assert_eq!(leaves(&mut settings), (false, false));
    click(&mut settings, "quit-with-last-window");
    assert_eq!(leaves(&mut settings), (true, true), "as they were");
}

/// Elsewhere there's no menu bar to have an icon in, nor a Dock to leave.
#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn no_menu_bar_icon_is_offered_where_theres_no_menu_bar(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    settings.simulate_resize(gpui::size(gpui::px(720.), gpui::px(4000.)));
    click(&mut settings, "pane-Windows");
    click(&mut settings, "quit-with-last-window");
    assert!(!testing::shows(&mut settings, "menu-bar-icon"));
}

/// Where the system is set to reduce motion, the screensaver's row says
/// why it doesn't start, as long as that's set; its switch still switches.
#[gpui::test]
fn the_screensavers_row_says_when_motion_reduced_keeps_it_from_starting(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-Windows");
    let says = |cx: &mut VisualTestContext| {
        testing::scroll_to(cx, "screensaver");
        (testing::painted(cx).iter()).any(|(text, _)| text.contains("reduce motion"))
    };
    assert!(!says(&mut settings));
    settings.update(|_, cx| motion::set_reduced(true, cx));
    assert!(says(&mut settings));
    click(&mut settings, "screensaver");
    assert!(!settings.update(|_, cx| cx.global::<Settings>().screensaver));
    assert!(says(&mut settings));
    settings.update(|_, cx| motion::set_reduced(false, cx));
    assert!(!says(&mut settings), "set no longer");
}
