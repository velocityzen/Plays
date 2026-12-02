use gpui::{Decorations, TestAppContext, Tiling};

use super::*;
use crate::ui::testing::{self, click, find, open_about, shows};
use crate::ui::theme::layout::TOOLBAR_HEIGHT;

#[gpui::test]
fn where_the_app_draws_the_decorations_about_has_close_alone_across_its_top(
    cx: &mut TestAppContext,
) {
    let (_, mut cx) = testing::start(cx);
    let mut about = open_about(&mut cx);
    assert!(!shows(&mut about, "title-bar"));

    about.simulate_decorations(Decorations::Client {
        tiling: Tiling::default(),
    });
    about.run_until_parked();
    let inside = find(&mut about, "framed-window");
    let bar = find(&mut about, "title-bar");
    assert_eq!((bar.top(), bar.size.height), (inside.top(), TOOLBAR_HEIGHT));
    assert!(!shows(&mut about, "minimize-window"), "it doesn't minimize");
    assert!(!shows(&mut about, "zoom-window"), "nor resize");
    click(&mut about, "title-bar");
    assert_eq!(about.moves(), 1);
    click(&mut about, "close-window");
    let open = cx
        .windows()
        .into_iter()
        .any(|window| window.downcast::<AboutView>().is_some());
    assert!(!open, "closed");
}
