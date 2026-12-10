use gpui::{Background, TestAppContext, VisualTestContext, rgb};

use super::*;
use crate::settings::{BlockFocus, FileNames, IconColor, TimeDuration, TimePrecision, TimeShown};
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

#[gpui::test]
fn how_the_time_shows_is_picked(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let shown = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().time);
    click(&mut settings, "pane-Appearance");
    testing::scroll_to(&mut settings, "time-ends");
    assert_eq!(shown(&mut settings), TimeShown::default(), "as it was");
    let titled = testing::painted(&mut settings)
        .iter()
        .any(|(text, _)| text == "Duration");
    assert!(titled, "the row titled Duration");
    let width = settings.update(|window, _| window.viewport_size().width);
    let last = testing::find(&mut settings, "time-precision-Frames");
    assert!(last.right() <= width, "{last:?} in {width:?}");
    click(&mut settings, "time-precision-Milliseconds");
    click(&mut settings, "time-duration-Time left");
    click(&mut settings, "time-ends");
    let picked = TimeShown {
        precision: TimePrecision::Milliseconds,
        duration: TimeDuration::Left,
        ends: true,
    };
    assert_eq!(shown(&mut settings), picked);
    click(&mut settings, "time-precision-Frames");
    assert_eq!(shown(&mut settings).precision, TimePrecision::Frames);
    click(&mut settings, "time-precision-Seconds");
    click(&mut settings, "time-duration-Total");
    click(&mut settings, "time-ends");
    assert_eq!(shown(&mut settings), TimeShown::default());
}
