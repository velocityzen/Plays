use gpui::TestAppContext;

use crate::api::{self, Invocation};
use crate::app::about::{REPOSITORY, SPONSORS};
use crate::testing;

#[gpui::test]
fn sponsor_plays_and_plays_on_github_open_their_pages(cx: &mut TestAppContext) {
    let (_, cx) = testing::start(cx);
    for (command, page) in [
        ("app.sponsor", SPONSORS),
        ("app.open_repository", REPOSITORY),
    ] {
        let ran = TestAppContext::update(&cx, |cx| api::run(Invocation::new(command), cx));
        cx.run_until_parked();
        assert!(ran.is_ok(), "{command}: {ran:?}");
        assert_eq!(cx.opened_url().as_deref(), Some(page), "{command}");
    }
}

/// The gallery is a debug build's alone.
#[cfg(debug_assertions)]
#[gpui::test]
fn show_components_opens_the_gallery_once(cx: &mut TestAppContext) {
    let (_, cx) = testing::start(cx);
    for _ in 0..2 {
        let done = TestAppContext::update(&cx, |cx| {
            api::run(Invocation::new("app.show_components"), cx)
        });
        cx.run_until_parked();
        assert_eq!(done, Ok(serde_json::Value::Null));
    }
    let galleries = TestAppContext::update(&cx, |cx| {
        cx.windows()
            .into_iter()
            .filter(|window| window.downcast::<ui::gallery::GalleryView>().is_some())
            .count()
    });
    assert_eq!(galleries, 1, "brought to the front, not opened again");
}
