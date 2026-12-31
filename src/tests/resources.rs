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

/// The fonts that a player's subtitles bring go to what draws the app's text.
#[gpui::test]
fn an_apps_players_load_fonts_into_its_text_system(cx: &mut TestAppContext) {
    cx.update(set_up_for_tests);
    let fonts = cx.update(|cx| Resources::of(cx).media.fonts.clone());
    fonts.unwrap().load(vec![b"a font".to_vec()]);
    let text_system = cx.update(|cx| cx.text_system().clone());
    let new = |font: &'static [u8]| text_system.add_fonts(vec![font.into()]).unwrap();
    assert_eq!([new(b"a font"), new(b"another")], [0, 1]);
}
