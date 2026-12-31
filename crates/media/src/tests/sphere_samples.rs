//! Files put in `ignore/`.

use super::*;
use ffmpeg_next::frame;

/// The first picture of `name`, decoded in software, and what its file says
/// about a sphere. `None`, said so, if it isn't there.
fn first_picture(name: &str) -> Option<(frame::Video, Immersive)> {
    let path = crate::testing::ignored(name)?;
    let mut input = ffmpeg_safe::input_file(&path).expect("the sample opens");
    let stream = (input.streams())
        .best(ffmpeg_next::media::Type::Video)
        .expect("video");
    let index = stream.index();
    let immersive = Immersive::of(&stream.parameters());
    let context = codec::context::Context::from_parameters(stream.parameters()).unwrap();
    let mut decoder = context.decoder().video().unwrap();
    let mut picture = frame::Video::empty();
    for (stream, packet) in input.packets() {
        if stream.index() == index
            && decoder.send_packet(&packet).is_ok()
            && decoder.receive_frame(&mut picture).is_ok()
        {
            return Some((picture, immersive));
        }
    }
    panic!("{name} has no picture");
}

/// The size of a view, in points.
const VIEW: (usize, usize) = (192, 108);

/// The points of a view to the front of `sphere` in which `picture` isn't
/// black, by row.
fn lit(picture: &frame::Video, sphere: &Sphere) -> Vec<Vec<usize>> {
    let area = (VIEW.0 as f32, VIEW.1 as f32);
    let front = Facing::default();
    let view = sphere.view(front, &Zoom::default(), area, Orientation::UPRIGHT);
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let (luma, stride) = ffmpeg_safe::plane(picture, 0).unwrap();
    let is_lit = |x: usize, y: usize| {
        let unit = [(x as f32 + 0.5) / area.0, (y as f32 + 0.5) / area.1];
        let at = sampled(&view, unit, [width as f32, height as f32]);
        let column = ((at.position[0] * width as f32) as usize).min(width - 1);
        let row = ((at.position[1] * height as f32) as usize).min(height - 1);
        at.shown && luma[row * stride + column] > 28
    };
    (0..VIEW.1)
        .map(|y| (0..VIEW.0).filter(|&x| is_lit(x, y)).collect())
        .collect()
}

/// The picture is a drawing of a board, seen from a camera that is turned in
/// all three ways. It says that it lines up with the view if a player turns
/// the sphere as the file says.
#[test]
fn a_board_in_a_turned_sphere_lines_up_with_the_view() {
    for name in ["360/ffmpeg/spherical.mov", "360/ffmpeg/spherical.mkv"] {
        let Some((picture, file)) = first_picture(name) else {
            return;
        };
        let spherical = file.spherical.expect("a sphere");
        assert_eq!(spherical.turned, [45., 30., 15.], "{name}");
        assert_eq!(file.projection(), Projection::Full, "{name}");
        // The file also names a tile, to test readers of files. The picture is
        // of the whole sphere.
        let covers = [0., 0., 1., 1.];
        let whole = Immersive {
            spherical: Some(Spherical {
                projection: SphericalProjection::Equirectangular { covers },
                ..spherical
            }),
            ..file
        };
        let size = (picture.width() as f32, picture.height() as f32);
        let rows = lit(&picture, &Sphere::new(None, &whole, size).unwrap());
        let first = rows
            .iter()
            .position(|row| !row.is_empty())
            .expect("a board");
        let last = rows.iter().rposition(|row| !row.is_empty()).unwrap();
        let left = *rows.iter().flatten().min().unwrap();
        let right = *rows.iter().flatten().max().unwrap();
        // As far from the left as from the right, and from the top as from the
        // bottom.
        assert!(left > 5 && first > 5, "{name}: at {left}, {first}");
        assert!(
            (left + right).abs_diff(VIEW.0 - 1) <= 2,
            "{name}: {left} to {right}"
        );
        assert!(
            (first + last).abs_diff(VIEW.1 - 1) <= 2,
            "{name}: {first} to {last}"
        );
        // Its upper and lower edges are level: each row there has squares on
        // both sides.
        for row in [first + 1, last - 1] {
            let (from, to) = (rows[row][0], rows[row][rows[row].len() - 1]);
            assert!(
                from < left + 16 && to + 16 > right,
                "{name}: {from} to {to}"
            );
        }
    }
}

/// Files of 360° and 180° video that do not name a projection that Plays
/// knows. The second one says that two pictures are side by side.
#[test]
fn a_choice_shows_a_file_that_names_no_known_projection() {
    let looks = [
        ("360/videojs-vr/eagle-360.mp4", Projection::Full, 1.),
        ("360/videojs-vr/video_180.mp4", Projection::Half, 0.5),
    ];
    for (name, choice, width) in looks {
        let Some((picture, file)) = first_picture(name) else {
            return;
        };
        let size = (picture.width() as f32, picture.height() as f32);
        assert_eq!(Sphere::new(None, &file, size), None, "{name}");
        let sphere = Sphere::new(Some(choice), &file, size).expect("a sphere");
        assert_eq!(sphere.eye(), [0., 0., width, 1.], "{name}");
    }
}
