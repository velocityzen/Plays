use gpui::{Bounds, TestAppContext, point, px, size};

use super::hooks::screens;
use super::*;

fn shown(screen: u32, shows: Shows) -> Shown {
    Shown {
        screen: Screen {
            id: screen,
            name: format!("Screen {screen}"),
            bounds: Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1080.))),
            built_in: false,
        },
        shows,
    }
}

#[gpui::test]
fn a_screen_follows_in_the_background(cx: &mut TestAppContext) {
    let fake = cx.update(screens);
    fake.connect_at("1", &[60.0, 24.0]);
    cx.update(|cx| follow(vec![shown(1, Shows::Video(24.0))], cx));
    assert_eq!(fake.tries(), 0, "not before this returned");
    cx.run_until_parked();
    assert_eq!(fake.rate("1"), 24.0);
    cx.update(|cx| follow(Vec::new(), cx));
    cx.run_until_parked();
    assert_eq!(fake.rate("1"), 60.0);
}

/// Full screen turned on and off faster than a screen changes: only the last
/// state matters.
#[gpui::test]
fn only_the_last_of_several_changes_reaches_the_screen(cx: &mut TestAppContext) {
    let fake = cx.update(screens);
    fake.connect_at("1", &[60.0, 50.0, 30.0, 24.0]);
    cx.update(|cx| {
        follow(vec![shown(1, Shows::Video(24.0))], cx);
        follow(vec![shown(1, Shows::Video(30.0))], cx);
        follow(vec![shown(1, Shows::Video(25.0))], cx);
    });
    cx.run_until_parked();
    assert_eq!(fake.rate("1"), 50.0);
    assert_eq!(fake.sets(), 2, "the first and the last");
    cx.update(|cx| {
        follow(vec![shown(1, Shows::Video(24.0))], cx);
        follow(Vec::new(), cx);
    });
    cx.run_until_parked();
    assert_eq!(fake.rate("1"), 60.0);
}

/// Most changes in the app have nothing to do with the screens.
#[gpui::test]
fn the_same_again_does_not_ask_the_screens(cx: &mut TestAppContext) {
    let fake = cx.update(screens);
    fake.connect_at("1", &[60.0, 24.0]);
    for _ in 0..3 {
        cx.update(|cx| follow(vec![shown(1, Shows::Video(24.0))], cx));
        cx.run_until_parked();
    }
    assert_eq!(fake.tries(), 1);
}

#[gpui::test]
fn a_screen_that_is_not_there_changes_nothing(cx: &mut TestAppContext) {
    let fake = cx.update(screens);
    cx.update(|cx| follow(vec![shown(7, Shows::Video(24.0))], cx));
    cx.run_until_parked();
    assert_eq!(fake.tries(), 0);
}
