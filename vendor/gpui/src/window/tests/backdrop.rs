//! Plays: a backdrop painted in a window, as the window says it drew it,
//! and what it asks done behind the window where that is see-through.

use super::*;
use crate::{
    Behind, BehindRegion, ContentMask, Context, IntoElement, Render, Styled, TestAppContext,
    Tiling, VisualTestContext, canvas, hsla,
};

/// The backdrop's element: 100 by 60 pixels, at 20 across and 30 down.
fn panel() -> Bounds<Pixels> {
    Bounds::new(point(px(20.), px(30.)), size(px(100.), px(60.)))
}

/// What the backdrop is clipped to: its element's right side cut off.
fn mask() -> Bounds<Pixels> {
    Bounds::new(point(px(10.), px(10.)), size(px(90.), px(80.)))
}

/// A backdrop with a halo 6 pixels wide and an opacity of its own of 0.8,
/// asking for what's behind the window to be blurred.
fn style() -> BackdropStyle {
    BackdropStyle {
        blur: px(12.),
        saturation: 1.4,
        brightness: 0.9,
        tint: hsla(0.6, 0.5, 0.4, 0.25),
        average: 0.2,
        refraction: px(8.),
        edge: px(4.),
        rim: 0.3,
        glow: 0.5,
        glow_color: hsla(0.1, 0.8, 0.6, 1.),
        halo: px(6.),
        opacity: 0.8,
        behind: Behind::Blurred,
    }
}

/// Paints `style()`'s backdrop for `panel()`, its corners rounded by 10,
/// within `mask()`, in an element faded to half.
struct Painted;

impl Render for Painted {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        canvas(
            |_, _, _| {},
            |_, (), window, _| {
                window.with_element_opacity(Some(0.5), |window| {
                    let mask = Some(ContentMask { bounds: mask() });
                    window.with_content_mask(mask, |window| {
                        let corners = Corners::all(px(10.));
                        window.paint_backdrop(panel(), corners, 0.6, style());
                    })
                })
            },
        )
        .size_full()
    }
}

/// A window that drew `Painted`, see-through if `transparent`.
fn drawn(transparent: bool, cx: &mut TestAppContext) -> VisualTestContext {
    let window = cx.add_window(|window, _| {
        if transparent {
            window.set_background_appearance(WindowBackgroundAppearance::Transparent);
        }
        Painted
    });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx
}

/// A backdrop is drawn as it's painted, faded as its element is too, and
/// the window says so: its element's bounds and style, its corners, and
/// where it draws, halo and all, within what it's clipped to.
#[crate::test]
fn a_backdrop_is_drawn_as_painted_faded_by_its_element_and_the_window_says_so(
    cx: &mut TestAppContext,
) {
    let mut cx = drawn(false, cx);
    let (backdrops, clips, corners) = cx.update(|window, _| {
        let backdrops = window.painted_backdrops();
        (
            backdrops,
            window.painted_backdrop_clips(),
            window.painted_backdrop_corners(),
        )
    });
    let faded = BackdropStyle {
        opacity: 0.4,
        ..style()
    };
    assert_eq!(backdrops, [(panel(), faded)]);
    assert_eq!(clips, [[panel(), panel().dilate(px(6.)), mask()]]);
    assert_eq!(corners, [Corners::all(px(10.))]);
}

/// A see-through window asks the system to blur what's behind it as far as
/// the backdrop shows, its clipped corners square, and an opaque one asks
/// for nothing, nor does one that was see-through once it's opaque.
#[crate::test]
fn a_see_through_window_asks_for_what_its_backdrops_ask_behind_it_and_an_opaque_one_for_nothing(
    cx: &mut TestAppContext,
) {
    let mut see_through = drawn(true, cx);
    let shown = Bounds::new(point(px(20.), px(30.)), size(px(80.), px(60.)));
    let region = BehindRegion {
        bounds: shown,
        corner_radii: Corners {
            top_left: px(10.),
            top_right: px(0.),
            bottom_right: px(0.),
            bottom_left: px(10.),
        },
        corner_smoothing: 0.6,
        opacity: 0.4,
        behind: Behind::Blurred,
    };
    assert_eq!(see_through.behind_regions(), [region]);
    see_through.update(|window, _| {
        window.set_background_appearance(WindowBackgroundAppearance::Opaque);
        window.refresh();
    });
    see_through.run_until_parked();
    assert_eq!(see_through.behind_regions(), []);
    let opaque = drawn(false, cx);
    assert_eq!(opaque.behind_regions(), []);
}

/// On the system's material, a window has what's behind it blurred under
/// the backdrops that ask, and but on macOS, which has a view for it, under
/// all of it, first. Opaque again, it has nothing blurred.
#[crate::test]
fn a_window_on_the_systems_material_is_blurred_whole_under_its_backdrops(cx: &mut TestAppContext) {
    let mut cx = drawn(true, cx);
    let asked = cx.behind_regions();
    assert_eq!(asked.len(), 1);
    let turn = |to, cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window.set_background_appearance(to);
            window.refresh();
        });
        cx.run_until_parked();
        cx.behind_regions()
    };
    for dark in [true, false] {
        let regions = turn(WindowBackgroundAppearance::Material { dark }, &mut cx);
        let (last, whole) = regions.split_last().expect("some");
        assert_eq!(last, &asked[0]);
        let size = cx.update(|window, _| window.viewport_size());
        if cfg!(target_os = "macos") {
            assert_eq!(whole, []);
        } else {
            let bounds = Bounds::new(Point::default(), size);
            assert_eq!(
                whole.iter().map(|each| each.bounds).collect::<Vec<_>>(),
                [bounds]
            );
        }
    }
    assert_eq!(turn(WindowBackgroundAppearance::Opaque, &mut cx), []);
}

/// All of a window is what's inside the margin the app draws its
/// decorations in, but by its tiled sides, whose corners are square.
#[test]
fn all_of_a_window_is_its_shape_inside_the_decorations_the_app_draws() {
    let whole = |decorations| {
        let region = whole_window(size(px(300.), px(200.)), decorations, px(10.), px(12.));
        assert_eq!((region.behind, region.opacity), (Behind::Blurred, 1.));
        let radii = region.corner_radii;
        (
            region.bounds,
            [
                radii.top_left,
                radii.top_right,
                radii.bottom_right,
                radii.bottom_left,
            ]
            .map(|radius| radius.0),
        )
    };
    let at = |left, top, width, height| {
        Bounds::new(point(px(left), px(top)), size(px(width), px(height)))
    };
    assert_eq!(
        whole(Decorations::Server),
        (at(0., 0., 300., 200.), [0.; 4]),
        "the system's decorations are around it"
    );
    let tiling = Tiling::default();
    assert_eq!(
        whole(Decorations::Client { tiling }),
        (at(10., 10., 280., 180.), [12.; 4])
    );
    let left = Tiling {
        left: true,
        ..tiling
    };
    assert_eq!(
        whole(Decorations::Client { tiling: left }),
        (at(0., 10., 290., 180.), [0., 12., 12., 0.])
    );
    let tiling = Tiling::tiled();
    assert_eq!(
        whole(Decorations::Client { tiling }),
        (at(0., 0., 300., 200.), [0.; 4])
    );
}

#[crate::test]
fn a_window_says_whether_the_system_blurs_whats_behind_it(cx: &mut TestAppContext) {
    let mut cx = drawn(true, cx);
    for blurs in [true, false] {
        cx.set_blurs_behind(blurs);
        assert_eq!(cx.update(|window, _| window.blurs_behind()), blurs);
    }
}
