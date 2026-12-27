use gpui::{
    Decorations, TestAppContext, Tiling, VisualTestContext, linear_color_stop, linear_gradient,
    point, rgb, size,
};

use super::*;
use crate::settings::{IconColor, Save, Settings, ThemeMode};
use crate::testing::{self, click, find, open_about, shows};
use ui::theme::frame::EDGE;
use ui::theme::layout::TOOLBAR_HEIGHT;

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

/// Whether About draws its icon in `color`'s gradient. (Its glyph, an
/// SVG, isn't drawn in tests, which have no assets.)
fn drawn_in(about: &mut VisualTestContext, color: IconColor) -> bool {
    let (top, bottom) = color.gradient();
    let gradient = linear_gradient(
        180.,
        linear_color_stop(rgb(top.0), 0.),
        linear_color_stop(rgb(bottom.0), ICON_GRADIENT),
    );
    about
        .update(|window, _| window.painted_quads())
        .iter()
        .any(|(bounds, background)| bounds.size == size(ICON, ICON) && *background == gradient)
}

#[gpui::test]
fn without_the_bundles_icon_about_draws_it_in_the_color_picked(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut about = open_about(&mut cx);
    assert!(drawn_in(&mut about, IconColor::Pink));

    for color in [IconColor::White, IconColor::Blue] {
        cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.icon_color = color));
        about.run_until_parked();
        assert!(drawn_in(&mut about, color), "{color:?}");
        assert!(!drawn_in(&mut about, IconColor::Pink), "{color:?}");
    }
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.theme = ThemeMode::Dark));
    about.run_until_parked();
    assert!(drawn_in(&mut about, IconColor::Blue), "another setting");
}

#[gpui::test]
fn about_keeps_its_size_with_its_buttons_where_every_windows_are(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut about = open_about(&mut cx);
    testing::decorated(&mut about, Tiling::default());
    assert_eq!(find(&mut about, "framed-window").origin, point(EDGE, EDGE));
    assert_eq!(testing::handles_shown(&mut about), [], "no handles");
    testing::assert_buttons_in_place(&mut about, "title-bar", "close-window");
}
