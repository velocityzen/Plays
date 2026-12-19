use super::*;

const BEFORE: Size<Pixels> = size(px(480.), px(320.));
const OUTPUT: Size<Pixels> = size(px(1920.), px(1080.));
const INSET: Pixels = px(10.);

/// A configure for a window neither full screen nor maximized, with
/// the size the compositor gives, if any.
fn floating(size: Option<Size<Pixels>>) -> InProgressConfigure {
    InProgressConfigure {
        size,
        fullscreen: false,
        maximized: false,
        resizing: false,
        tiling: Tiling::default(),
    }
}

/// `size` with the inset on each side.
fn outer(size: Size<Pixels>) -> Size<Pixels> {
    size + crate::size(INSET * 2., INSET * 2.)
}

#[test]
fn leaving_full_screen_with_no_size_takes_back_the_size_from_before() {
    assert_eq!(
        floating_size(&floating(None), true, false, BEFORE, INSET),
        Some(BEFORE)
    );
}

#[test]
fn leaving_full_screen_with_a_size_takes_that_size() {
    let given = size(px(800.), px(600.));
    assert_eq!(
        floating_size(&floating(Some(given)), true, false, BEFORE, INSET),
        Some(outer(given))
    );
}

#[test]
fn leaving_maximized_takes_back_the_size_from_before_whatever_is_given() {
    for given in [None, Some(OUTPUT)] {
        assert_eq!(
            floating_size(&floating(given), false, true, BEFORE, INSET),
            Some(BEFORE)
        );
    }
}

#[test]
fn a_window_staying_out_of_full_screen_takes_the_size_given_if_any() {
    let given = size(px(800.), px(600.));
    assert_eq!(
        floating_size(&floating(Some(given)), false, false, BEFORE, INSET),
        Some(outer(given))
    );
    assert_eq!(
        floating_size(&floating(None), false, false, BEFORE, INSET),
        None,
        "it stays the size it is"
    );
}

#[test]
fn edges_that_are_tiled_have_no_inset() {
    let given = size(px(800.), px(600.));
    let configure = InProgressConfigure {
        tiling: Tiling {
            left: true,
            ..Tiling::default()
        },
        ..floating(Some(given))
    };
    assert_eq!(
        floating_size(&configure, false, false, BEFORE, INSET),
        Some(size(given.width + INSET, given.height + INSET * 2.))
    );
}

#[test]
fn a_windows_geometry_is_within_its_inset_in_the_surfaces_own_pixels() {
    assert_eq!(
        window_geometry(outer(BEFORE), INSET, Tiling::default()),
        Bounds::new(crate::point(10, 10), crate::size(480, 320))
    );
    let left_half = Tiling {
        top: true,
        bottom: true,
        left: true,
        right: false,
    };
    assert_eq!(
        window_geometry(BEFORE, INSET, left_half),
        Bounds::new(crate::point(0, 0), crate::size(470, 320))
    );
    assert_eq!(
        window_geometry(size(INSET * 2., INSET * 2.), INSET, Tiling::default()).size,
        crate::size(1, 1),
        "never empty"
    );
}

#[test]
fn a_floating_window_is_rounded_within_its_inset_in_device_pixels() {
    let (shape, radii) = window_shape(BEFORE, INSET, Tiling::default(), px(12.), 2.);
    assert_eq!(
        shape,
        Bounds::new(
            crate::point(ScaledPixels(20.), ScaledPixels(20.)),
            crate::size(ScaledPixels(920.), ScaledPixels(600.)),
        )
    );
    assert_eq!(radii, Corners::all(ScaledPixels(24.)));
}

#[test]
fn corners_by_a_tiled_side_are_square() {
    let tiling = Tiling {
        left: true,
        top: true,
        ..Tiling::default()
    };
    let (shape, radii) = window_shape(BEFORE, INSET, tiling, px(12.), 1.);
    assert_eq!(
        shape,
        Bounds::new(
            crate::point(ScaledPixels(0.), ScaledPixels(0.)),
            crate::size(ScaledPixels(470.), ScaledPixels(310.)),
        )
    );
    let none = ScaledPixels(0.);
    assert_eq!(
        radii,
        Corners {
            top_left: none,
            top_right: none,
            bottom_right: ScaledPixels(12.),
            bottom_left: none,
        }
    );
    let left = Tiling {
        left: true,
        ..Tiling::default()
    };
    let (_, radii) = window_shape(BEFORE, INSET, left, px(12.), 1.);
    assert_eq!(
        radii,
        Corners {
            top_left: none,
            bottom_left: none,
            ..Corners::all(ScaledPixels(12.))
        },
        "tiled on the left alone, the right's are round"
    );
    let (_, radii) = window_shape(BEFORE, INSET, Tiling::tiled(), px(12.), 1.);
    assert_eq!(radii, Corners::all(none), "maximized or full screen");
}
