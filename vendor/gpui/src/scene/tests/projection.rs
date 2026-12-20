//! Plays: projective transforms of the plane, how they're put together
//! and scaled to device pixels, and the scene's list of them.

use super::*;

/// Moves the plane 10 across and 5 down, W at least a half.
const MOVED: Projection = Projection {
    matrix: [[1., 0., 10.], [0., 1., 5.], [0., 0., 1.]],
    floor: 0.5,
    stretch: 1.,
};

/// Shrinks the plane the farther right it is, W at least a quarter, and
/// stretches glyphs twice as wide.
const TILTED: Projection = Projection {
    matrix: [[1., 0., 0.], [0., 1., 0.], [0.01, 0., 1.]],
    floor: 0.25,
    stretch: 2.,
};

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<ScaledPixels> {
    Bounds::new(
        point(ScaledPixels(x), ScaledPixels(y)),
        crate::size(ScaledPixels(width), ScaledPixels(height)),
    )
}

/// A point shows at X / W and Y / W: as it is through the identity, moved
/// through a move, and nearer the origin the farther right it is through
/// a tilt.
#[test]
fn a_point_shows_divided_by_its_w() {
    assert_eq!(Projection::IDENTITY.apply([3., 4.]), [3., 4.]);
    assert_eq!(MOVED.apply([3., 4.]), [13., 9.]);
    assert_eq!(TILTED.apply([100., 40.]), [50., 20.]);
}

/// What would be behind the eye, its W below the floor, shows far off in
/// front of it, divided by the floor.
#[test]
fn a_point_behind_the_eye_shows_divided_by_the_floor() {
    let behind = Projection {
        matrix: [[1., 0., 0.], [0., 1., 0.], [-0.01, 0., 1.]],
        ..TILTED
    };
    assert_eq!(behind.apply([50., 10.]), [100., 20.]);
    assert_eq!(behind.apply([200., 10.]), [800., 40.]);
}

/// One projection after another shows a point where the inner one shows
/// it seen through the outer, its floor the greater of theirs and its
/// stretch both.
#[test]
fn a_projection_after_another_shows_the_inners_point_through_the_outer() {
    let both = MOVED.after(&TILTED);
    let point = [100., 40.];
    assert_eq!(both.apply(point), MOVED.apply(TILTED.apply(point)));
    assert_eq!(both.apply(point), [60., 25.]);
    assert_eq!((both.floor, both.stretch), (0.5, 2.));
    assert_eq!(TILTED.after(&MOVED).floor, 0.5);
}

/// Scaled to device pixels, a projection shows a point in device pixels
/// where it shows it in pixels, scaled.
#[test]
fn a_projection_scaled_shows_points_in_device_pixels() {
    let both = MOVED.after(&TILTED);
    let scaled = both.scaled(2.);
    for [x, y] in [[0., 0.], [100., 40.], [-30., 7.]] {
        let [across, down] = both.apply([x, y]);
        assert_eq!(scaled.apply([x * 2., y * 2.]), [across * 2., down * 2.]);
    }
    assert_eq!((scaled.floor, scaled.stretch), (both.floor, both.stretch));
}

/// The scene numbers its projections from 1, keeps each one's rows padded
/// to four and its floor, and says around where bounds show through it.
#[test]
fn the_scene_keeps_each_projection_numbered_from_one_its_rows_padded() {
    let mut scene = Scene::default();
    assert_eq!(scene.push_projection(&MOVED), 1);
    assert_eq!(scene.push_projection(&TILTED), 2);
    assert_eq!(
        scene.projections,
        [
            ProjectionMatrix {
                rows: [[1., 0., 10., 0.], [0., 1., 5., 0.], [0., 0., 1., 0.]],
                least: 0.5,
                pad: [0; 3],
            },
            ProjectionMatrix {
                rows: [[1., 0., 0., 0.], [0., 1., 0., 0.], [0.01, 0., 1., 0.]],
                least: 0.25,
                pad: [0; 3],
            },
        ]
    );
    let [moved, tilted] = scene.projections[..] else {
        unreachable!()
    };
    assert_eq!(
        moved.bounds(&rect(0., 0., 20., 10.)),
        rect(10., 5., 20., 10.)
    );
    // Its right side shows half as high, and its corners at the top and
    // bottom of the left.
    assert_eq!(
        tilted.bounds(&rect(0., -40., 100., 80.)),
        rect(0., -40., 50., 80.)
    );
}

/// Bounds that go behind the eye show divided by the floor.
#[test]
fn bounds_behind_the_eye_show_divided_by_the_floor() {
    let mut scene = Scene::default();
    scene.push_projection(&Projection {
        matrix: [[1., 0., 0.], [0., 1., 0.], [-0.01, 0., 1.]],
        ..TILTED
    });
    let behind = scene.projections[0];
    assert_eq!(
        behind.bounds(&rect(50., 0., 150., 10.)),
        rect(100., 0., 700., 40.)
    );
}
