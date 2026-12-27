use gpui::{TestAppContext, Tiling, VisualTestContext, WindowHandle, px};

use super::*;
use crate::testing::{self, assert_buttons_in_place, decorated};

/// The gallery's window, if it is open.
fn open_gallery(cx: &TestAppContext) -> Option<WindowHandle<GalleryView>> {
    TestAppContext::update(cx, |cx| {
        cx.windows()
            .into_iter()
            .find_map(|window| window.downcast::<GalleryView>())
    })
}

/// The UI set up, and the gallery opened.
fn gallery(cx: &mut TestAppContext) -> VisualTestContext {
    cx.update(testing::set_up);
    assert!(cx.update(|cx| GalleryView::open_window(None, cx)));
    cx.run_until_parked();
    let gallery = open_gallery(cx).expect("a gallery");
    let gallery = VisualTestContext::from_window(gallery.into(), cx);
    gallery.run_until_parked();
    gallery
}

#[gpui::test]
fn opens_once_and_draws_every_size(cx: &mut TestAppContext) {
    let mut gallery = gallery(cx);
    let again = TestAppContext::update(&gallery, |cx| GalleryView::open_window(None, cx));
    gallery.run_until_parked();
    assert!(!again, "brought to the front, not opened again");
    let galleries = TestAppContext::update(&gallery, |cx| {
        cx.windows()
            .into_iter()
            .filter(|window| window.downcast::<GalleryView>().is_some())
            .count()
    });
    assert_eq!(galleries, 1);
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
    let mut gallery = gallery(cx);
    assert!(!testing::shows(&mut gallery, "title-bar"));
    assert_eq!(testing::find(&mut gallery, "gallery").top(), px(0.));

    decorated(&mut gallery, Tiling::default());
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
    assert!(open_gallery(&gallery).is_none(), "closed");
}

#[gpui::test]
fn its_buttons_are_where_every_window_has_them(cx: &mut TestAppContext) {
    let mut gallery = gallery(cx);
    assert_buttons_in_place(&mut gallery, "title-bar", "minimize-window");
}
