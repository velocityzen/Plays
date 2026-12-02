use gpui::{TestAppContext, VisualTestContext};

use super::*;
use crate::ui::testing::{self, click, open_settings};

#[gpui::test]
fn turning_the_next_episode_off_and_on_sets_it(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let on =
        |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().play_next_episode);
    click(&mut settings, "pane-Playback");
    testing::scroll_to(&mut settings, "next-episode");
    assert!(on(&mut settings), "on by default");
    click(&mut settings, "next-episode");
    assert!(!on(&mut settings), "off");
    click(&mut settings, "next-episode");
    assert!(on(&mut settings), "on again");
}
