use std::sync::Arc;

use gpui::TestAppContext;

use super::*;
use crate::app::set_up_for_tests;

/// Everything the app plays has the same decoders, frames and encoders, also
/// when it's set up again; two apps in one process share none.
#[gpui::test]
fn an_app_keeps_one_of_each_and_two_apps_share_none(
    cx: &mut TestAppContext,
    other: &mut TestAppContext,
) {
    let of = |cx: &mut TestAppContext| {
        cx.update(set_up_for_tests);
        cx.update(|cx| Resources::of(cx).clone())
    };
    let same = |a: &Resources, b: &Resources| {
        [
            Arc::ptr_eq(&a.media.decoders, &b.media.decoders),
            Arc::ptr_eq(&a.media.files, &b.media.files),
            Arc::ptr_eq(&a.encoders, &b.encoders),
        ]
    };
    let (first, again, apart) = (of(cx), of(cx), of(other));
    assert_eq!(same(&first, &again), [true; 3]);
    assert_eq!(same(&first, &apart), [false; 3]);
}
