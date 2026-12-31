use hegel::TestCase;
use hegel::generators as gs;

use super::*;

fn number(tc: &TestCase, least: f32, most: f32) -> f32 {
    tc.draw(gs::floats::<f32>().min_value(least).max_value(most))
}

fn a_facing(tc: &TestCase) -> Facing {
    Facing {
        yaw: number(tc, -180., 180.),
        pitch: number(tc, -90., 90.),
    }
}

/// A block of any shape.
fn an_area(tc: &TestCase) -> (f32, f32) {
    (number(tc, 50., 4000.), number(tc, 50., 4000.))
}

fn a_zoom(tc: &TestCase) -> Zoom {
    Zoom::default().at_scale(number(tc, 1., 16.))
}

fn a_viewer(tc: &TestCase) -> Orientation {
    let turns = gs::integers::<i32>().min_value(0).max_value(3);
    Orientation::new(tc.draw(turns), tc.draw(gs::booleans()))
}

/// A sphere of any projection, turned any way.
fn a_sphere(tc: &TestCase) -> Sphere {
    let projections = Projection::ALL[1..].to_vec();
    let projection = tc.draw(gs::sampled_from(projections));
    let picture = (number(tc, 256., 8192.), number(tc, 256., 8192.));
    let mut sphere = Sphere::new(Some(projection), &Immersive::default(), picture)
        .expect("every projection but flat covers a sphere");
    sphere.turned = [
        number(tc, -180., 180.),
        number(tc, -90., 90.),
        number(tc, -180., 180.),
    ];
    sphere
}

/// The direction that the point `position` of the picture of `view` has, as
/// the projection is defined: the way back from `sampled`.
fn direction(view: &SphereView, position: [f32; 2]) -> [f64; 3] {
    let covers = view.covers.map(f64::from);
    let at = position.map(f64::from);
    match view.mapping {
        SphereMapping::Flat => unreachable!("no sphere"),
        SphereMapping::Equirectangular => {
            let longitude = (covers[0] + at[0] * covers[2] - 0.5) * std::f64::consts::TAU;
            let latitude = (covers[1] + at[1] * covers[3] - 0.5) * std::f64::consts::PI;
            let level = latitude.cos();
            [
                longitude.sin() * level,
                latitude.sin(),
                longitude.cos() * level,
            ]
        }
        SphereMapping::CubeMap => {
            let cell = [(at[0] * 3.).floor().min(2.), (at[1] * 2.).floor().min(1.)];
            let u = ((at[0] * 3. - cell[0]) * 2. - 1.) / covers[0];
            let v = ((at[1] * 2. - cell[1]) * 2. - 1.) / covers[1];
            match (cell[0] as u8, cell[1] as u8) {
                (0, 0) => [1., v, -u],
                (1, 0) => [-1., v, u],
                (2, 0) => [-u, -1., -v],
                (0, _) => [-u, 1., v],
                (1, _) => [u, v, 1.],
                _ => [-u, v, -1.],
            }
        }
        SphereMapping::Fisheye => {
            let [x, y] = [0, 1].map(|i| (at[i] - 0.5) / covers[1 + i]);
            let reach = x.hypot(y);
            let (aside, ahead) = (reach * covers[0]).sin_cos();
            let along = if reach > 0. { aside / reach } else { 0. };
            [x * along, y * along, ahead]
        }
    }
}

/// The angle between two directions, in radians.
fn angle(one: [f64; 3], other: [f64; 3]) -> f64 {
    let dot: f64 = (0..3).map(|i| one[i] * other[i]).sum();
    let cross: [f64; 3] = std::array::from_fn(|i| {
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        one[j] * other[k] - one[k] * other[j]
    });
    let across = cross.iter().map(|part| part * part).sum::<f64>().sqrt();
    across.atan2(dot)
}

/// The direction of the point `unit` of `view`.
fn toward(view: &SphereView, unit: [f32; 2]) -> [f64; 3] {
    let off = unit.map(|part| f64::from(part) * 2. - 1.);
    std::array::from_fn(|i| {
        f64::from(view.forward[i])
            + off[0] * f64::from(view.across[i])
            + off[1] * f64::from(view.down[i])
    })
}

/// From a pixel to its place in the picture, and from there back to the
/// direction of the pixel.
#[hegel::test(test_cases = 500)]
fn a_pixel_goes_to_its_place_in_the_picture_and_back(tc: TestCase) {
    let sphere = a_sphere(&tc);
    let area = an_area(&tc);
    let view = sphere.view(a_facing(&tc), &a_zoom(&tc), area, a_viewer(&tc));
    let unit = [number(&tc, 0., 1.), number(&tc, 0., 1.)];
    // So fine that holding a place a texel from the edge moves it little.
    let texels = [1e6; 2];
    let found = sampled(&view, unit, texels);
    if !found.shown {
        return;
    }
    let off = angle(direction(&view, found.position), toward(&view, unit));
    assert!(off < 2e-3, "{off} radians off: {found:?}");
}

/// No line shows at the back: just left and right of where the ends of the
/// picture meet, both ends are mixed nearly alike.
#[hegel::test]
fn the_ends_of_a_picture_meet_with_no_seam(tc: TestCase) {
    let width = number(&tc, 256., 8192.);
    let sphere = Sphere::new(
        Some(Projection::Full),
        &Immersive::default(),
        (width, width / 2.),
    );
    let sphere = sphere.unwrap();
    let texels = [width, width / 2.];
    let pitch = number(&tc, -80., 80.);
    // The light of a picture that is as light at one end as at the other is
    // continuous there, whatever it is: here, 0 at the left and 1 at the right.
    let light = |yaw: f32| {
        let zoom = Zoom::default().at_scale(16.);
        let facing = Facing { yaw, pitch };
        let view = sphere.view(facing, &zoom, (100., 100.), Orientation::UPRIGHT);
        let found = sampled(&view, [0.5; 2], texels);
        let end = |at: f32| f32::from(u8::from(at > 0.5));
        let (here, there) = (end(found.position[0]), end(found.beyond[0]));
        here + (there - here) * found.mixed
    };
    // From one side to the other in steps of a fifth of a texel.
    let step = 360. / width / 5.;
    let lights: Vec<f32> = (-10..=10)
        .map(|at| light(180. + at as f32 * step))
        .collect();
    for pair in lights.windows(2) {
        assert!((pair[1] - pair[0]).abs() < 0.25, "{lights:?}");
    }
    assert_eq!((lights[0], lights[20]), (1., 0.));
}

/// A drag of a few pixels and one the same way back shows the same again,
/// unless an edge stopped it.
#[hegel::test]
fn a_drag_and_one_back_look_the_same_way_again(tc: TestCase) {
    let sphere = Sphere {
        turned: [0.; 3],
        ..a_sphere(&tc)
    };
    let (area, zoom, viewer) = (an_area(&tc), a_zoom(&tc), a_viewer(&tc));
    let middle = Facing {
        yaw: number(&tc, -5., 5.),
        pitch: number(&tc, -5., 5.),
    };
    let from = sphere.held(middle, &zoom, area, viewer);
    let by = (number(&tc, -5., 5.), number(&tc, -5., 5.));
    let there = sphere.moved(from, by, &zoom, area, viewer);
    let back = sphere.moved(there, (-by.0, -by.1), &zoom, area, viewer);
    let stopped = sphere.held(there, &zoom, area, viewer) == there
        && (there.yaw - from.yaw).abs() < 1e-6
        && by.0.abs() > 1.;
    if !stopped {
        // Lines of longitude are a little nearer to each other there.
        assert!((back.yaw - from.yaw).abs() < 0.5, "{from:?} {back:?}");
        assert!((back.pitch - from.pitch).abs() < 0.5, "{from:?} {back:?}");
    }
}

/// Wherever a drag goes, the direction is one, and what a view shows of a
/// part of a sphere has none of the black around it in its middle.
#[hegel::test]
fn a_drag_never_looks_past_the_picture(tc: TestCase) {
    let sphere = Sphere {
        turned: [number(&tc, -180., 180.), 0., 0.],
        ..a_sphere(&tc)
    };
    let (area, viewer) = (an_area(&tc), a_viewer(&tc));
    let mut facing = Facing::default();
    let mut zoom = Zoom::default();
    for _ in 0..tc.draw(gs::integers::<usize>().min_value(1).max_value(6)) {
        zoom = a_zoom(&tc);
        let by = (number(&tc, -9000., 9000.), number(&tc, -9000., 9000.));
        facing = sphere.moved(facing, by, &zoom, area, viewer);
        assert!((-180. ..=180.).contains(&facing.yaw), "{facing:?}");
        assert!((-90. ..=90.).contains(&facing.pitch), "{facing:?}");
    }
    let view = sphere.view(facing, &zoom, area, viewer);
    assert!(sampled(&view, [0.5; 2], [4096.; 2]).shown, "{facing:?}");
}
