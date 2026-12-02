use gpui::{Decorations, TestAppContext, Tiling, VisualTestContext, px};
use serde_json::Value;

use super::*;
use crate::api::{self, Invocation};
use crate::testing;

#[gpui::test]
fn opens_once_from_its_command_and_draws_every_size(cx: &mut TestAppContext) {
    let (_, cx) = testing::start(cx);
    for _ in 0..2 {
        let done = TestAppContext::update(&cx, |cx| {
            api::run(Invocation::new("app.show_components"), cx)
        });
        cx.run_until_parked();
        assert_eq!(done, Ok(Value::Null));
    }
    let galleries: Vec<_> = TestAppContext::update(&cx, |cx| {
        cx.windows()
            .into_iter()
            .filter_map(|window| window.downcast::<GalleryView>())
            .collect()
    });
    assert_eq!(galleries.len(), 1, "brought to the front, not opened again");

    let mut gallery = VisualTestContext::from_window(galleries[0].into(), &cx);
    for button in [
        "normal-small",
        "normal-selected-medium",
        "primary-disabled-large",
    ] {
        testing::find(&mut gallery, button);
    }
}

#[gpui::test]
fn where_the_app_draws_the_decorations_its_title_bar_stays_over_what_scrolls(
    cx: &mut TestAppContext,
) {
    let (_, cx) = testing::start(cx);
    TestAppContext::update(&cx, |cx| GalleryView::open_window(None, cx));
    cx.run_until_parked();
    let gallery = TestAppContext::update(&cx, |cx| {
        cx.windows()
            .into_iter()
            .find_map(|window| window.downcast::<GalleryView>())
            .expect("a gallery")
    });
    let mut gallery = VisualTestContext::from_window(gallery.into(), &cx);
    gallery.run_until_parked();
    assert!(!testing::shows(&mut gallery, "title-bar"));
    assert_eq!(testing::find(&mut gallery, "gallery").top(), px(0.));

    gallery.simulate_decorations(Decorations::Client {
        tiling: Tiling::default(),
    });
    gallery.run_until_parked();
    let inside = testing::find(&mut gallery, "framed-window");
    let bar = testing::find(&mut gallery, "title-bar");
    assert_eq!(bar.top(), inside.top());
    assert!(testing::find(&mut gallery, "gallery").top() >= bar.bottom());
    for button in ["minimize-window", "zoom-window", "close-window"] {
        assert!(testing::shows(&mut gallery, button), "{button}");
    }
    testing::click(&mut gallery, "title-bar");
    assert_eq!(gallery.moves(), 1);
    testing::click(&mut gallery, "close-window");
    let open = TestAppContext::update(&cx, |cx| {
        cx.windows()
            .into_iter()
            .any(|window| window.downcast::<GalleryView>().is_some())
    });
    assert!(!open, "closed");
}
