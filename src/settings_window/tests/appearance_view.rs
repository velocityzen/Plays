use gpui::{Background, TestAppContext, VisualTestContext, rgb};

use super::*;
use crate::settings::{ControlsSize, FileNames, IconColor};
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
    let last = testing::find(&mut settings, "file-names-Full file name");
    assert!(last.right() <= width, "{last:?} in {width:?}");
    let first = testing::find(&mut settings, "file-names-Off");
    assert!(
        first.right() <= last.left(),
        "Off first, Full file name last"
    );
    click(&mut settings, "file-names-File name only");
    assert_eq!(shown(&mut settings), (FileNames::NoExtension, true));
    click(&mut settings, "file-names-Off");
    assert_eq!(shown(&mut settings), (FileNames::Off, true));
    click(&mut settings, "file-details");
    assert_eq!(shown(&mut settings), (FileNames::Off, false));
    click(&mut settings, "file-names-Full file name");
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
fn how_wide_the_controls_are_is_picked(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let size =
        |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().controls_size);
    click(&mut settings, "pane-Appearance");
    testing::scroll_to(&mut settings, "controls-size-Compact");
    let titled = testing::painted(&mut settings)
        .iter()
        .any(|(text, _)| text == "Controls size");
    assert!(titled, "the row titled Controls size");
    assert_eq!(size(&mut settings), ControlsSize::Full, "as it was");
    click(&mut settings, "controls-size-Compact");
    assert_eq!(size(&mut settings), ControlsSize::Compact);
    click(&mut settings, "controls-size-Full width");
    assert_eq!(size(&mut settings), ControlsSize::Full);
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
    assert!(!titled("Show duration as") && !titled("Show end time"));
}
