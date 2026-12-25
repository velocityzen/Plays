use gpui::{Background, TestAppContext, VisualTestContext, rgb};

use super::*;
use crate::settings::{BlockFocus, ControlsSize, FileNames, IconColor};
use crate::testing::{self, click, open_settings};

#[gpui::test]
fn how_much_of_a_files_name_shows_and_its_details_are_picked(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let shown = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let s = cx.global::<Settings>();
            (s.file_names, s.file_details)
        })
    };
    click(&mut settings, "pane-Appearance");
    testing::scroll_to(&mut settings, "file-details");
    assert_eq!(shown(&mut settings), (FileNames::Full, true), "all of it");
    let width = settings.update(|window, _| window.viewport_size().width);
    let last = testing::find(&mut settings, "file-names-Full File Name");
    assert!(last.right() <= width, "{last:?} in {width:?}");
    let first = testing::find(&mut settings, "file-names-Off");
    assert!(
        first.right() <= last.left(),
        "Off first, Full File Name last"
    );
    click(&mut settings, "file-names-File Name Only");
    assert_eq!(shown(&mut settings), (FileNames::NoExtension, true));
    click(&mut settings, "file-names-Off");
    assert_eq!(shown(&mut settings), (FileNames::Off, true));
    click(&mut settings, "file-details");
    assert_eq!(shown(&mut settings), (FileNames::Off, false));
    click(&mut settings, "file-names-Full File Name");
    click(&mut settings, "file-details");
    assert_eq!(shown(&mut settings), (FileNames::Full, true));
}

#[gpui::test]
fn the_icons_color_is_picked_from_its_swatches(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let color = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().icon_color);
    click(&mut settings, "pane-Appearance");
    let titled = testing::painted(&mut settings)
        .iter()
        .any(|(text, _)| text == "Icon color");
    assert!(titled, "the row titled Icon color");
    assert_eq!(color(&mut settings), IconColor::Pink, "as it was");
    let first = testing::find(&mut settings, "icon-color-Pink");
    let last = testing::find(&mut settings, "icon-color-White");
    assert!(first.right() <= last.left(), "Pink first, White last");
    let width = settings.update(|window, _| window.viewport_size().width);
    assert!(last.right() <= width, "{last:?} in {width:?}");
    let quads = settings.update(|window, _| window.painted_quads());
    for (color, selector) in [
        (IconColor::Pink, "icon-color-Pink"),
        (IconColor::Blue, "icon-color-Blue"),
        (IconColor::White, "icon-color-White"),
    ] {
        let swatch = testing::find(&mut settings, selector);
        let painted: Background = rgb(color.gradient().1.0).into();
        let shown = quads.iter().any(|(bounds, background)| {
            swatch.contains(&bounds.center()) && *background == painted
        });
        assert!(shown, "{color:?}, its icon's color below its gradient");
    }

    click(&mut settings, "icon-color-Blue");
    assert_eq!(color(&mut settings), IconColor::Blue);
    click(&mut settings, "icon-color-White");
    assert_eq!(color(&mut settings), IconColor::White);
    testing::tab_to(&mut settings, "icon-color");
    testing::press(&mut settings, "right");
    assert_eq!(color(&mut settings), IconColor::White, "the last stays");
    testing::press(&mut settings, "left");
    assert_eq!(color(&mut settings), IconColor::Black);
    click(&mut settings, "icon-color-Pink");
    assert_eq!(color(&mut settings), IconColor::Pink);
}

#[gpui::test]
fn the_block_focus_is_picked(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let focus = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().block_focus);
    click(&mut settings, "pane-Appearance");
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
fn how_wide_the_controls_are_is_picked(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let size =
        |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().controls_size);
    click(&mut settings, "pane-Appearance");
    let titled = testing::painted(&mut settings)
        .iter()
        .any(|(text, _)| text == "Player controls size");
    assert!(titled, "the row titled Player controls size");
    assert_eq!(size(&mut settings), ControlsSize::Full, "as it was");
    testing::scroll_to(&mut settings, "controls-size-Compact");
    click(&mut settings, "controls-size-Compact");
    assert_eq!(size(&mut settings), ControlsSize::Compact);
    click(&mut settings, "controls-size-Full width");
    assert_eq!(size(&mut settings), ControlsSize::Full);
}

#[gpui::test]
fn marking_the_block_in_front_is_turned_on_and_off(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let marked =
        |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().mark_block_in_front);
    click(&mut settings, "pane-Appearance");
    let titled = testing::painted(&mut settings)
        .iter()
        .any(|(text, _)| text == "Mark block in front");
    assert!(titled, "the row titled Mark block in front");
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
    click(&mut settings, "pane-Appearance");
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
    click(&mut settings, "pane-Appearance");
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
    click(&mut settings, "pane-Appearance");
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
    click(&mut settings, "pane-Appearance");
    click(&mut settings, "quit-with-last-window");
    assert!(!testing::shows(&mut settings, "menu-bar-icon"));
}

#[gpui::test]
fn the_time_under_the_seek_bar_is_set_in_playback_not_here(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    // Tall enough for every row.
    settings.simulate_resize(gpui::size(gpui::px(720.), gpui::px(4000.)));
    click(&mut settings, "pane-Appearance");
    assert!(
        testing::shows(&mut settings, "file-details"),
        "its own rows"
    );
    for row in ["time-precision-Seconds", "time-duration-Total", "time-ends"] {
        assert!(!testing::shows(&mut settings, row), "{row} here");
    }
    let painted = testing::painted(&mut settings);
    let titled = |title: &str| painted.iter().any(|(text, _)| text == title);
    assert!(!titled("Duration") && !titled("When it ends"));
}

/// Where the system is set to reduce motion, the screensaver's row says
/// why it doesn't start, as long as that's set; its switch still switches.
#[gpui::test]
fn the_screensavers_row_says_when_motion_reduced_keeps_it_from_starting(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-Appearance");
    let says = |cx: &mut VisualTestContext| {
        testing::scroll_to(cx, "screensaver");
        (testing::painted(cx).iter()).any(|(text, _)| text.contains("reduce motion"))
    };
    assert!(!says(&mut settings));
    settings.update(|_, cx| motion::reduce(true, cx));
    assert!(says(&mut settings));
    click(&mut settings, "screensaver");
    assert!(!settings.update(|_, cx| cx.global::<Settings>().screensaver));
    assert!(says(&mut settings));
    settings.update(|_, cx| motion::reduce(false, cx));
    assert!(!says(&mut settings), "set no longer");
}
