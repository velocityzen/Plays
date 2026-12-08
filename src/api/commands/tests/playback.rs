use gpui::TestAppContext;
use serde_json::json;

use crate::api::{self, Invocation, Target};
use crate::settings::Settings;
use crate::testing;

#[gpui::test]
fn the_countdown_to_the_next_episode_is_shown_and_hidden(cx: &mut TestAppContext) {
    let (_, cx) = testing::start(cx);
    let run = |command: &str| {
        let ran = TestAppContext::update(&cx, |cx| api::run(Invocation::new(command), cx));
        assert!(ran.is_ok(), "{command}: {ran:?}");
        TestAppContext::update(&cx, |cx| {
            let state = api::state("app.next_episode_countdown.toggle", &Target::default(), cx);
            let on = cx.global::<Settings>().next_episode_countdown;
            assert_eq!(state.ok(), Some(json!(on)), "says it as it is");
            on
        })
    };
    assert!(
        !run("app.next_episode_countdown.toggle"),
        "on by default, then off"
    );
    assert!(!run("app.next_episode_countdown.off"), "off still");
    assert!(run("app.next_episode_countdown.on"));
    assert!(run("app.next_episode_countdown.on"), "on still");
    assert!(!run("app.next_episode_countdown.off"));
    assert!(run("app.next_episode_countdown.toggle"));
}
