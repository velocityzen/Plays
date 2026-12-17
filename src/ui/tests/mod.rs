use std::time::Duration;

use gpui::TestAppContext;

use super::{Hooks, now};
use crate::hooks::Unhooked;

/// Without a test's hooks, the UI goes by the system's clock, whatever the
/// executor's says. A test's UI goes by the executor's.
#[gpui::test]
fn without_a_tests_hooks_the_ui_goes_by_the_systems_clock(cx: &mut TestAppContext) {
    cx.executor().advance_clock(Duration::from_secs(60 * 60));
    cx.update(|cx| {
        let executors = cx.background_executor().now();
        assert!(<Unhooked as Hooks>::now(cx) < executors);
        assert_eq!(now(cx), executors);
    });
}
