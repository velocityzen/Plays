use ffmpeg_next::format::Pixel;
use ffmpeg_next::frame;
use gpui::Content;

use super::*;
use crate::canvas::Canvas;
use crate::testing::canvas;

/// A picture for one eye, 200 pixels to 90 degrees.
const WHOLE: (f32, f32) = (800., 400.);

/// `picture` with the projection `choice`, of a file that says nothing.
fn chosen(choice: Projection, picture: (f32, f32)) -> Sphere {
    Sphere::new(Some(choice), &Immersive::default(), picture).expect("a sphere")
}

fn facing(yaw: f32, pitch: f32) -> Facing {
    Facing { yaw, pitch }
}

/// Where the middle of a square view of `sphere` samples the picture, looking
/// `facing`.
fn in_the_middle(sphere: &Sphere, facing: Facing) -> Sampled {
    let zoom = Zoom::default().at_scale(16.);
    let view = sphere.view(facing, &zoom, (100., 100.), Orientation::UPRIGHT);
    sampled(&view, [0.5; 2], [800., 400.])
}

fn assert_near(found: [f32; 2], expected: [f32; 2]) {
    let off = (0..2).map(|i| (found[i] - expected[i]).abs());
    assert!(
        off.fold(0., f32::max) < 1e-3,
        "{found:?} is not {expected:?}"
    );
}

#[test]
fn the_whole_sphere_has_longitude_across_and_latitude_down() {
    let sphere = chosen(Projection::Full, WHOLE);
    for (yaw, pitch, expected) in [
        (0., 0., [0.5, 0.5]),
        (90., 0., [0.75, 0.5]),
        (-90., 0., [0.25, 0.5]),
        (0., 45., [0.5, 0.25]),
        (45., -45., [0.625, 0.75]),
    ] {
        let found = in_the_middle(&sphere, facing(yaw, pitch));
        assert_near(found.position, expected);
        assert!(found.shown);
        assert_eq!(found.mixed, 0.);
    }
    // At the back, the two ends meet, half of each.
    let back = in_the_middle(&sphere, facing(180., 0.));
    assert!((back.mixed - 0.5).abs() < 0.01, "{back:?}");
    let ends = [back.position[0], back.beyond[0]].map(|at| at.min(1. - at));
    assert!(ends.iter().all(|end| *end < 0.002), "{back:?}");
    assert!((back.position[0] - back.beyond[0]).abs() > 0.99);
}

#[test]
fn half_a_sphere_is_in_front_and_black_behind() {
    let sphere = chosen(Projection::Half, (400., 400.));
    let view = |facing: Facing| {
        // Past what the user can turn to.
        let [forward, right, down] = axes(facing.yaw, facing.pitch, 0.);
        let four = |[x, y, z]: [f32; 3]| [x, y, z, 0.];
        let view = SphereView {
            forward: four(forward),
            across: four(right.map(|side| side * 0.01)),
            down: four(down.map(|side| side * 0.01)),
            covers: sphere.covers,
            mapping: sphere.mapping,
            pad: [0; 3],
        };
        sampled(&view, [0.5; 2], [400., 400.])
    };
    assert_near(view(facing(0., 0.)).position, [0.5, 0.5]);
    assert_near(view(facing(45., 0.)).position, [0.75, 0.5]);
    assert!(view(facing(89., 0.)).shown);
    assert!(!view(facing(91., 0.)).shown);
    assert!(!view(facing(180., 0.)).shown);
    assert!(view(facing(0., 90.)).shown, "straight up");
}

#[test]
fn a_cube_has_six_faces_the_top_one_with_the_front_up() {
    let sphere = chosen(Projection::CubeMap, (600., 400.));
    // The middle of each face: three across, two down.
    let (columns, rows) = ([1. / 6., 0.5, 5. / 6.], [0.25, 0.75]);
    for (yaw, pitch, expected) in [
        (90., 0., [columns[0], rows[0]]),
        (-90., 0., [columns[1], rows[0]]),
        (0., 90., [columns[2], rows[0]]),
        (0., -90., [columns[0], rows[1]]),
        (0., 0., [columns[1], rows[1]]),
        (180., 0., [columns[2], rows[1]]),
    ] {
        let found = in_the_middle(&sphere, facing(yaw, pitch));
        assert_near(found.position, expected);
    }
    // Up from the front is the top of the face on top, and down from the back
    // is the top of the one below.
    let up = in_the_middle(&sphere, facing(0., 50.)).position;
    assert!((up[0] - columns[2]).abs() < 1e-3 && up[1] < 0.1, "{up:?}");
    let down = in_the_middle(&sphere, facing(180., -50.)).position;
    assert!((down[0] - columns[0]).abs() < 1e-3, "{down:?}");
    assert!((0.5..0.6).contains(&down[1]), "{down:?}");
}

#[test]
fn a_lens_goes_as_far_from_its_middle_as_the_angle() {
    // Wider than its circle, as cameras store it.
    let sphere = chosen(Projection::Fisheye, (640., 400.));
    assert_near(in_the_middle(&sphere, facing(0., 0.)).position, [0.5, 0.5]);
    // Half of the way to the edge at 45 degrees, 100 of its 200 pixels.
    let right = in_the_middle(&sphere, facing(30., 0.)).position;
    assert_near(right, [0.5 + 200. / 3. / 640., 0.5]);
    let up = in_the_middle(&sphere, facing(0., 30.)).position;
    assert_near(up, [0.5, 0.5 - 200. / 3. / 400.]);
}

/// What a file says, with the sphere turned.
fn file(projection: SphericalProjection, turned: [f32; 3]) -> Immersive {
    Immersive {
        spherical: Some(Spherical { projection, turned }),
        stereo: None,
    }
}

const COVERS_ALL: SphericalProjection = SphericalProjection::Equirectangular {
    covers: [0., 0., 1., 1.],
};

#[test]
fn a_file_turns_its_sphere_and_a_choice_of_another_projection_does_not() {
    // Its middle is 90 degrees to the left, or 30 degrees up.
    for (turned, there) in [
        ([90., 0., 0.], facing(-90., 0.)),
        ([0., 30., 0.], facing(0., 30.)),
        ([-60., 20., 0.], facing(60., 20.)),
    ] {
        let sphere = Sphere::new(None, &file(COVERS_ALL, turned), WHOLE).unwrap();
        assert_near(in_the_middle(&sphere, there).position, [0.5, 0.5]);
    }
    // Rolled counterclockwise, its right side is above its middle.
    let rolled = Sphere::new(None, &file(COVERS_ALL, [0., 0., 90.]), WHOLE).unwrap();
    let above = in_the_middle(&rolled, facing(0., 45.));
    assert_near(above.position, [0.625, 0.5]);

    // The same projection chosen is still the file's.
    let turned = file(COVERS_ALL, [90., 0., 0.]);
    let same = Sphere::new(Some(Projection::Full), &turned, WHOLE);
    assert_eq!(same, Sphere::new(None, &turned, WHOLE));
    let other = Sphere::new(Some(Projection::Half), &turned, WHOLE).unwrap();
    assert_eq!(other, chosen(Projection::Half, WHOLE));
}

#[test]
fn a_flat_picture_or_one_of_no_size_is_no_sphere() {
    let sphere = file(COVERS_ALL, [0.; 3]);
    let none = Immersive::default();
    assert_eq!(Sphere::new(None, &none, WHOLE), None);
    assert_eq!(Sphere::new(Some(Projection::Flat), &sphere, WHOLE), None);
    for size in [(0., 400.), (800., 0.)] {
        assert_eq!(Sphere::new(None, &sphere, size), None);
    }
}

#[test]
fn a_file_names_its_projection() {
    let tile = |width| SphericalProjection::Equirectangular {
        covers: [0.1, 0., width, 1.],
    };
    for (says, name) in [
        (COVERS_ALL, Projection::Full),
        (tile(0.75), Projection::Full),
        (tile(0.5), Projection::Half),
        // The lens of a 180° video that shows 207°.
        (tile(0.575), Projection::Half),
        (
            SphericalProjection::CubeMap { padding: 4 },
            Projection::CubeMap,
        ),
        (SphericalProjection::Fisheye, Projection::Fisheye),
    ] {
        assert_eq!(file(says, [0.; 3]).projection(), name);
    }
    assert_eq!(Immersive::default().projection(), Projection::Flat);
}

#[test]
fn the_shape_of_a_picture_says_how_two_eyes_are_packed() {
    let eye = |choice, size| chosen(choice, size).eye();
    let (one, left, top) = ([0., 0., 1., 1.], [0., 0., 0.5, 1.], [0., 0., 1., 0.5]);
    use Projection::{CubeMap, Fisheye, Full, Half};
    for (projection, size, expected) in [
        (Full, (3840., 1920.), one),
        // Stretched to 16:9, as players take it.
        (Full, (3840., 2160.), one),
        (Full, (3840., 3840.), top),
        (Full, (7680., 1920.), left),
        (Half, (2048., 2048.), one),
        (Half, (4096., 2048.), left),
        (Half, (2048., 4096.), top),
        (CubeMap, (1536., 1024.), one),
        (CubeMap, (1536., 2048.), top),
        (Fisheye, (1920., 1080.), one),
        (Fisheye, (3840., 1920.), left),
    ] {
        assert_eq!(eye(projection, size), expected, "{projection:?} {size:?}");
    }
    // A file that says it is right, whatever its shape.
    let says = |stereo| Immersive {
        stereo: Some(stereo),
        ..file(COVERS_ALL, [0.; 3])
    };
    let mono = Sphere::new(None, &says(Stereo::Mono), (3840., 3840.)).unwrap();
    assert_eq!(mono.eye(), one);
    let swapped = Stereo::SideBySide { swapped: true };
    let swapped = Sphere::new(None, &says(swapped), (3840., 3840.)).unwrap();
    assert_eq!(swapped.eye(), [0.5, 0., 0.5, 1.], "the left eye's");
    assert_eq!(swapped.eye_size(), (1920., 3840.));
}

#[test]
fn half_a_sphere_turns_as_far_as_it_goes() {
    let sphere = chosen(Projection::Half, (400., 400.));
    let square = (100., 100.);
    let turned = |by, zoom: &Zoom| {
        let upright = Orientation::UPRIGHT;
        sphere.moved(Facing::default(), by, zoom, square, upright)
    };
    // 100 degrees of 180 show: 40 are left on each side.
    let wide = Zoom::default();
    let right = turned((-1e4, 0.), &wide);
    assert!((right.yaw - 40.).abs() < 1e-3, "{right:?}");
    let up = turned((0., 1e4), &wide);
    assert!((up.pitch - 40.).abs() < 1e-3, "{up:?}");
    // Zoomed in, further.
    let near = turned((-1e4, 0.), &Zoom::default().at_scale(4.));
    assert!((70. ..90.).contains(&near.yaw), "{near:?}");
    // The whole sphere goes round, and no further than straight up.
    let whole = chosen(Projection::Full, WHOLE);
    let upright = Orientation::UPRIGHT;
    let mut facing = Facing::default();
    let mut seen_behind = false;
    for _ in 0..40 {
        facing = whole.moved(facing, (-20., 0.), &wide, square, upright);
        assert!((-180. ..180.).contains(&facing.yaw), "{facing:?}");
        seen_behind |= facing.yaw < -90.;
    }
    assert!(seen_behind);
    let up = whole.moved(facing, (0., 1e4), &wide, square, upright);
    assert_eq!(up.pitch, 90.);
}

#[test]
fn a_picture_with_less_than_a_view_stays_in_the_middle() {
    // A tile of 36 by 18 degrees to the left of the front.
    let covers = [0.3, 0.45, 0.1, 0.1];
    let tile = file(SphericalProjection::Equirectangular { covers }, [0.; 3]);
    let sphere = Sphere::new(None, &tile, WHOLE).unwrap();
    let (zoom, square) = (Zoom::default(), (100., 100.));
    let upright = Orientation::UPRIGHT;
    let held = sphere.moved(facing(0., 0.), (500., -300.), &zoom, square, upright);
    assert!((held.yaw + 54.).abs() < 1e-3, "{held:?}");
    assert!(held.pitch.abs() < 1e-3, "{held:?}");
}

#[test]
fn a_direction_that_is_not_a_number_is_the_front() {
    let sphere = chosen(Projection::Full, WHOLE);
    let (zoom, square) = (Zoom::default(), (100., 100.));
    let upright = Orientation::UPRIGHT;
    let lost = facing(f32::NAN, f32::INFINITY);
    let held = sphere.held(lost, &zoom, square, upright);
    assert_eq!(held, Facing::default());
    // Nor does an area with no size give one.
    let view = sphere.view(lost, &zoom, (0., 0.), upright);
    assert!(view.forward.iter().all(|part| part.is_finite()));
}

#[test]
fn a_viewer_turns_and_mirrors_the_view() {
    let sphere = chosen(Projection::Full, WHOLE);
    let (zoom, square) = (Zoom::default(), (100., 100.));
    let at = |viewer, unit| {
        let view = sphere.view(Facing::default(), &zoom, square, viewer);
        sampled(&view, unit, [800., 400.]).position
    };
    // A quarter turn clockwise: the left of the view is its bottom.
    let turned = Orientation::new(1, false);
    let (left, bottom) = ([0.1, 0.5], [0.5, 0.9]);
    assert_near(at(turned, left), at(Orientation::UPRIGHT, bottom));
    let mirrored = Orientation::new(0, true);
    assert_near(at(mirrored, left), at(Orientation::UPRIGHT, [0.9, 0.5]));
    // A drag takes along what is under the pointer all the same.
    for viewer in [turned, mirrored] {
        let zoom = Zoom::default().at_scale(8.);
        let sees = |facing, unit| {
            let view = sphere.view(facing, &zoom, square, viewer);
            sampled(&view, unit, [800., 400.]).position
        };
        let front = Facing::default();
        let moved = sphere.moved(front, (20., 10.), &zoom, square, viewer);
        assert_near(sees(moved, [0.7, 0.6]), sees(front, [0.5, 0.5]));
    }
}

#[test]
fn projections_step_round_by_way_of_the_files() {
    let mut projection = None;
    for each in Projection::ALL {
        projection = Projection::step(projection, false);
        assert_eq!(projection, Some(each));
        assert_eq!(Projection::from_key(each.key()), Some(each));
    }
    assert_eq!(Projection::step(projection, false), None);
    assert_eq!(Projection::step(None, true), projection);
    assert_eq!(Projection::from_key("dome"), None);
}

/// What `picture`, all of one sphere, shows of itself as `view`, 32 by 18
/// pixels, on the CPU.
fn viewed(picture: Canvas, view: SphereView) -> Vec<[u16; 3]> {
    let content = Content {
        sphere: view,
        ..Content::default()
    };
    picture.viewed(&content, (32, 18)).pixels
}

#[test]
fn a_screenshot_shows_the_view_and_black_where_there_is_no_picture() {
    // Red in front, green behind.
    let picture = || {
        canvas(64, 32, |x, _| match x {
            16..48 => [65535, 0, 0],
            _ => [0, 65535, 0],
        })
    };
    let sphere = chosen(Projection::Full, (64., 32.));
    let zoom = Zoom::default().at_scale(4.);
    let at = |sphere: &Sphere, facing| {
        let area = (320., 180.);
        sphere.view(facing, &zoom, area, Orientation::UPRIGHT)
    };
    let front = viewed(picture(), at(&sphere, facing(0., 0.)));
    assert!(front.iter().all(|pixel| *pixel == [65535, 0, 0]));
    // The two ends of the picture meet there, with no line between them.
    let back = viewed(picture(), at(&sphere, facing(180., 0.)));
    assert!(back.iter().all(|pixel| *pixel == [0, 65535, 0]));
    // Half a sphere, looking past its edge.
    let covers = [0.45, 0., 0.05, 1.];
    let tile = file(SphericalProjection::Equirectangular { covers }, [0.; 3]);
    let tile = Sphere::new(None, &tile, (32., 32.)).unwrap();
    let white = canvas(32, 32, |_, _| [65535; 3]);
    let shown = viewed(white, at(&tile, facing(0., 0.)));
    assert_eq!(shown[9 * 32], [0; 3], "to the left of the tile");
    assert_eq!(shown[9 * 32 + 16], [65535; 3]);
}

/// A 4:2:0 frame, `width` by `height`, whose luma differs pixel by pixel, and
/// whose chroma changes evenly from side to side.
fn varied(width: u32, height: u32) -> frame::Video {
    let mut frame = frame::Video::new(Pixel::YUV420P, width, height);
    for plane in 0..3 {
        let (data, stride) = ffmpeg_safe::plane_mut(&mut frame, plane).unwrap();
        for (y, row) in data.chunks_mut(stride).enumerate() {
            for (x, sample) in row.iter_mut().enumerate() {
                *sample = match plane {
                    0 => 60 + (y * 37 + x * 61) % 130,
                    1 => 112 + x,
                    _ => 112 + y,
                } as u8;
            }
        }
    }
    frame
}

/// `frame` as the GPU draws `content` of it on `width` by `height` pixels, or
/// `None`, saying so, with no GPU.
fn drawn(
    frame: &frame::Video,
    (width, height): (u32, u32),
    content: Content,
) -> Option<Vec<[f32; 4]>> {
    use gpui::{Bounds, DevicePixels, Upscaling, point, px, size};

    let bounds = Bounds::new(
        point(px(0.), px(0.)),
        size(px(width as f32), px(height as f32)),
    );
    let at = size(DevicePixels(width as i32), DevicePixels(height as i32));
    #[cfg(target_os = "macos")]
    {
        let mut converter = crate::videotoolbox::Converter::new().unwrap();
        let surface = (converter.upload(frame, frame.width(), frame.height())).unwrap();
        let (buffer, look) = surface.for_drawing(crate::picture::Look::default());
        let mut drawing = gpui::OffscreenSurfaces::new(at, 1.);
        Some(drawing.draw_content(&[(bounds, buffer, look)], content, Upscaling::Smooth))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let picture = crate::yuv::YuvConverter::default().convert(frame, None);
        let frames = [(bounds, picture.unwrap().unwrap().frame.clone())];
        let curve = crate::hdr::ToneCurve::default();
        match gpui::render_offscreen_content(at, &frames, 1., curve, content, Upscaling::Smooth) {
            Ok(drawn) => Some(drawn),
            Err(err) => {
                test_skipped::skip(test_skipped::Need::Gpu, &format!("no GPU here ({err:#})"));
                None
            }
        }
    }
}

/// The pixel of `picture`, `width` by `height`, at `at`, in fractions of it,
/// between those around it.
fn pixel_at(picture: &[[f32; 4]], (width, height): (usize, usize), at: [f32; 2]) -> [f32; 4] {
    let along = |at: f32, length: usize| {
        let at = (at * length as f32 - 0.5).clamp(0., length as f32 - 1.);
        let first = (at as usize).min(length - 2);
        (first, at - first as f32)
    };
    let ((x, right), (y, below)) = (along(at[0], width), along(at[1], height));
    let row = |y: usize| -> [f32; 4] {
        let [one, other] = [x, x + 1].map(|x| picture[y * width + x]);
        std::array::from_fn(|c| one[c] + (other[c] - one[c]) * right)
    };
    let [top, bottom] = [y, y + 1].map(row);
    std::array::from_fn(|c| top[c] + (bottom[c] - top[c]) * below)
}

/// Checks that the GPU's `view` into `frame`, whose sphere is in the part
/// `part` of it, is what `sampled` finds in `flat`, the frame drawn flat. The
/// edges of faces and of what is covered are left out, where a hair decides.
fn assert_drawn_as_sampled(
    frame: &frame::Video,
    flat: &[[f32; 4]],
    view: SphereView,
    part: gpui::ContentTransform,
) {
    const SHOWN: (u32, u32) = (96, 54);
    let size = (frame.width(), frame.height());
    let content = Content {
        sphere: view,
        part,
        ..Content::default()
    };
    let shown = drawn(frame, SHOWN, content).unwrap();
    let (width, height) = (size.0 as usize, size.1 as usize);
    let length = |[x, y]: [f32; 2]| (x * width as f32).hypot(y * height as f32);
    let texels = [length(part.across), length(part.down)];
    let within = |[u, v]: [f32; 2]| -> [f32; 2] {
        std::array::from_fn(|i| part.origin[i] + u * part.across[i] + v * part.down[i])
    };
    let mut compared = 0;
    for (at, pixel) in shown.iter().enumerate() {
        let (x, y) = (at as u32 % SHOWN.0, at as u32 / SHOWN.0);
        let unit = |by: f32| {
            [
                (x as f32 + 0.5 + by) / SHOWN.0 as f32,
                (y as f32 + 0.5 + by) / SHOWN.1 as f32,
            ]
        };
        let [found, before, after] = [0., -1., 1.].map(|by| sampled(&view, unit(by), texels));
        let apart = |other: &Sampled| {
            let off = |i: usize| (found.position[i] - other.position[i]).abs();
            off(0).max(off(1)) > 0.1 || found.shown != other.shown
        };
        if apart(&before) || apart(&after) {
            continue;
        }
        let expected: [f32; 4] = if found.shown {
            let here = pixel_at(flat, (width, height), within(found.position));
            let there = pixel_at(flat, (width, height), within(found.beyond));
            std::array::from_fn(|c| here[c] + (there[c] - here[c]) * found.mixed)
        } else {
            [0., 0., 0., 1.]
        };
        let off = (0..4).map(|c| (pixel[c] - expected[c]).abs());
        assert!(
            off.fold(0., f32::max) < 0.025,
            "{:?} at ({x}, {y}): {pixel:?}, not {expected:?}",
            view.mapping
        );
        compared += 1;
    }
    assert!(compared > shown.len() / 2, "{compared} pixels");
}

/// The shaders find each pixel of a view where `sampled` does: in every
/// projection, in every direction, also in the picture for one eye of two and
/// in a file stored turned.
#[test]
fn the_gpu_draws_a_view_as_sampled_finds_it() {
    let zoom = Zoom::default().at_scale(1.5);
    let area = (96., 54.);
    let whole = gpui::ContentTransform::IDENTITY;
    let top = gpui::ContentTransform {
        down: [0., 0.5],
        ..whole
    };
    let turned = gpui::ContentTransform {
        origin: [0., 1.],
        across: [0., -1.],
        down: [1., 0.],
    };
    let frame = varied(64, 32);
    let Some(flat) = drawn(&frame, (64, 32), Content::default()) else {
        return;
    };
    for projection in [
        Projection::Full,
        Projection::Half,
        Projection::CubeMap,
        Projection::Fisheye,
    ] {
        for (part, eye) in [(whole, (64., 32.)), (top, (64., 16.)), (turned, (32., 64.))] {
            let mut sphere = chosen(projection, eye);
            sphere.turned = [5., -10., 15.];
            let around = [(35., 20.), (0., 0.), (130., -40.), (-175., 5.), (20., 85.)];
            // Every way in the whole frame, and one in each part.
            let looks = if part == whole {
                &around[..]
            } else {
                &around[..1]
            };
            for &(yaw, pitch) in looks {
                let upright = Orientation::UPRIGHT;
                let view = sphere.view(facing(yaw, pitch), &zoom, area, upright);
                assert_drawn_as_sampled(&frame, &flat, view, part);
            }
        }
    }
}

/// HDR is tone mapped in a view as it is in a flat picture: a frame of one
/// color is of the same color in both.
#[test]
fn hdr_has_the_same_colors_in_a_view_as_in_a_flat_picture() {
    use ffmpeg_next::color::{Primaries, Range, Space, TransferCharacteristic as Transfer};

    for transfer in [Transfer::SMPTE2084, Transfer::ARIB_STD_B67, Transfer::BT709] {
        let mut frame = frame::Video::new(Pixel::YUV420P10LE, 64, 32);
        for (plane, code) in [700u16, 430, 590].into_iter().enumerate() {
            let (data, _) = ffmpeg_safe::plane_mut(&mut frame, plane).unwrap();
            data.as_chunks_mut().0.fill(code.to_le_bytes());
        }
        frame.set_color_range(Range::MPEG);
        frame.set_color_space(Space::BT2020NCL);
        frame.set_color_primaries(Primaries::BT2020);
        frame.set_color_transfer_characteristic(transfer);
        let Some(flat) = drawn(&frame, (32, 18), Content::default()) else {
            return;
        };
        let sphere = chosen(Projection::Full, (64., 32.));
        let upright = Orientation::UPRIGHT;
        let view = sphere.view(facing(170., 30.), &Zoom::default(), (32., 18.), upright);
        let content = Content {
            sphere: view,
            ..Content::default()
        };
        let shown = drawn(&frame, (32, 18), content).unwrap();
        let color = flat[9 * 32 + 16];
        assert!(color[0] > color[2], "{transfer:?}: {color:?}");
        for pixel in &shown {
            let off = (0..4).map(|c| (pixel[c] - color[c]).abs());
            // As far off as dithering puts it.
            assert!(
                off.fold(0., f32::max) < 0.006,
                "{transfer:?}: {pixel:?}, not {color:?}"
            );
        }
    }
}
