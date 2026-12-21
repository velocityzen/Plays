//! Plays: a Wayland window's shape, as it is tiled.

use super::*;

const BEFORE: Size<Pixels> = crate::size(px(480.), px(320.));
const INSET: Pixels = px(10.);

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
