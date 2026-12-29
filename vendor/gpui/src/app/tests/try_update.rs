//! Plays: an update from code that the system can call at any time.

use crate::TestAppContext;

/// An update in the middle of another is refused. One before it and one after
/// it are not.
#[crate::test]
fn the_app_is_updated_only_while_nothing_else_updates_it(cx: &mut TestAppContext) {
    let app = cx.update(|cx| cx.to_async());
    assert_eq!(app.try_update(|_| 1).unwrap(), 1);
    let within = app.try_update(|_| app.try_update(|_| 2).is_err());
    assert!(within.unwrap(), "refused in the middle of an update");
    assert_eq!(app.try_update(|_| 3).unwrap(), 3, "taken after it");
}
