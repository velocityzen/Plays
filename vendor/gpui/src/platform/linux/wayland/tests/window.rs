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

/// Twice as wide as it's tall.
const TWICE: crate::HeldShape = crate::HeldShape {
    ratio: 2.,
    base: size(px(0.), px(0.)),
    min: size(px(100.), px(50.)),
};

/// How big a window `now` big, inside its inset, goes with `configure`.
fn shaped(
    hold: &mut crate::ShapeHold,
    configure: &InProgressConfigure,
    now: Size<Pixels>,
) -> Option<Size<Pixels>> {
    let configure = InProgressConfigure {
        size: configure.size.map(outer),
        ..*configure
    };
    let inset = crate::size(INSET * 2., INSET * 2.);
    shaped_size(hold, &configure, outer(now), INSET).map(|size| size - inset)
}

/// Dragged, a window is in the shape it holds inside its inset, and stays
/// so as the compositor ends the resize with the size it last asked for.
#[test]
fn a_window_dragged_is_in_its_shape_once_let_go_too() {
    let mut hold = crate::ShapeHold::default();
    hold.hold(Some(TWICE));
    let now = size(px(400.), px(200.));
    let asked = size(px(600.), px(200.));
    let dragging = InProgressConfigure {
        resizing: true,
        ..floating(Some(asked))
    };
    let held = size(px(600.), px(300.));
    assert_eq!(shaped(&mut hold, &dragging, now), Some(held));
    assert_eq!(shaped(&mut hold, &floating(Some(asked)), held), Some(held));
    // Asked again, as it's put in front, it stays.
    assert_eq!(shaped(&mut hold, &floating(Some(held)), held), Some(held));
}

/// A window tiled takes the size the compositor gives it, and one given
/// none stays as it is.
#[test]
fn a_window_tiled_or_given_no_size_isnt_shaped() {
    let mut hold = crate::ShapeHold::default();
    hold.hold(Some(TWICE));
    let now = size(px(400.), px(200.));
    let half = size(px(960.), px(1080.));
    let tiled = InProgressConfigure {
        size: Some(half),
        tiling: Tiling {
            left: true,
            ..Tiling::default()
        },
        ..floating(None)
    };
    assert_eq!(shaped_size(&mut hold, &tiled, now, INSET), Some(half));
    assert_eq!(shaped(&mut hold, &floating(None), now), None);
}
