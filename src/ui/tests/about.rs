use gpui::{Decorations, TestAppContext, Tiling};

use super::*;
use crate::ui::testing::{self, click, find, open_about, shows};
use crate::ui::theme::layout::TOOLBAR_HEIGHT;

#[test]
fn spells_the_build_date() {
    assert_eq!(spell_date("2026-11-18"), "18 November 2026");
    assert_eq!(spell_date("2027-01-02"), "2 January 2027");
    assert_eq!(spell_date("soon"), "soon");
    assert!(release_date().ends_with(char::is_numeric));
}

#[test]
fn the_copyright_is_the_licenses() {
    let license = "MIT License\n\nCopyright (c) 2026 2dubs LLC\n\nPermission is…";
    assert_eq!(copyright_in(license).as_deref(), Some("© 2026 2dubs LLC"));
    assert_eq!(copyright_in("MIT License"), None);
    assert_eq!(Some(copyright()), copyright_in(LICENSE));
}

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
