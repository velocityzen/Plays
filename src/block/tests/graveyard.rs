use gpui::{ImageId, TestAppContext};

use super::*;

/// Without a test's hooks, a graveyard goes by the system's time, whatever
/// the executor's says, and notes no image it drops.
#[gpui::test]
fn without_a_tests_hooks_a_graveyard_goes_by_the_systems_time(cx: &mut TestAppContext) {
    let executor = cx.executor();
    executor.advance_clock(Duration::from_secs(60 * 60));
    assert!(<Unhooked as Hooks>::now(&executor) < executor.now());
    assert_eq!(size_of::<Unhooked>(), 0);
    Unhooked.dropping(ImageId(1));
}

/// A test's graveyard goes by the executor's time, and notes each image
/// it drops, for each of its clones to see.
#[gpui::test]
fn a_tests_graveyard_goes_by_the_executors_time_and_notes_what_it_drops(cx: &mut TestAppContext) {
    let executor = cx.executor();
    executor.advance_clock(Duration::from_secs(60 * 60));
    let graveyard = Graveyard::new(&executor);
    assert_eq!(graveyard.now(), executor.now());
    graveyard.hooks.dropping(ImageId(1));
    graveyard.clone().hooks.dropping(ImageId(2));
    assert_eq!(graveyard.dropped(), [ImageId(1), ImageId(2)]);
}
