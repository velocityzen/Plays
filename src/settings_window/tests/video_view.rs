use gpui::{TestAppContext, VisualTestContext};

use super::*;
use crate::screens::refresh_rate::hooks;
use crate::testing::{self, click, open_settings};

/// Whether the Video pane has the row for the refresh rate.
fn has_row(settings: &mut VisualTestContext) -> bool {
    click(settings, "pane-Video");
    (testing::painted(settings).iter()).any(|(text, _)| text == "Match refresh rate")
}

#[gpui::test]
fn matching_the_refresh_rate_is_turned_on_and_off(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let matches =
        |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().match_refresh_rate);
    assert!(has_row(&mut settings));
    assert!(!matches(&mut settings), "off till it's turned on");
    testing::scroll_to(&mut settings, "match-refresh-rate");
    click(&mut settings, "match-refresh-rate");
    assert!(matches(&mut settings));
    click(&mut settings, "match-refresh-rate");
    assert!(!matches(&mut settings), "and off again");
}

/// As on Wayland, where the compositor can keep the rate to itself.
#[gpui::test]
fn the_refresh_rate_is_not_offered_where_it_cannot_change(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    cx.update(|_, cx| hooks::set_possible(false, cx));
    let mut settings = open_settings(&mut cx);
    assert!(!has_row(&mut settings));
}
