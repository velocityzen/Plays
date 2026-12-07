//! The rows Settings' panes are made of, by keyboard.

use gpui::{TestAppContext, VisualTestContext};

use crate::settings::{Rgb, Save, Settings};
use crate::testing::{self, click, open_settings, press, tab_to};

#[gpui::test]
fn arrows_pick_the_color_before_or_after_the_one_picked(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let color =
        |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().subtitles.color);
    let (white, yellow, green) = (Rgb(0xffffff), Rgb(0xffd60a), Rgb(0x30d158));
    click(&mut settings, "pane-Subtitles");
    tab_to(&mut settings, "subtitle-color");

    press(&mut settings, "left");
    assert_eq!(color(&mut settings), white, "the first stays");
    press(&mut settings, "right");
    assert_eq!(color(&mut settings), yellow);
    press(&mut settings, "down");
    assert_eq!(color(&mut settings), green);
    press(&mut settings, "up");
    assert_eq!(color(&mut settings), yellow);
    press(&mut settings, "alt-right");
    assert_eq!(color(&mut settings), yellow, "not with a modifier");

    // From a color not among them, the first.
    settings.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.subtitles.color = Rgb(0x123456));
    });
    press(&mut settings, "right");
    assert_eq!(color(&mut settings), white);
}
