//! Plays: scenes drawn with Metal off screen and read back.

use super::*;
use crate::{
    Background, Bounds, ContentMask, Path, Pixels, Quad, offscreen::half_to_f32, point, px, red,
    size,
};

fn offscreen() -> MetalOffscreen {
    MetalOffscreen::new().unwrap()
}

fn frame(width: i32, height: i32) -> Size<DevicePixels> {
    size(DevicePixels(width), DevicePixels(height))
}

/// A scene of red over `quads`, at a scale of 1, within `frame`.
fn scene(frame: Size<DevicePixels>, quads: &[Bounds<Pixels>]) -> Scene {
    let viewport = Bounds::new(point(px(0.), px(0.)), frame.map(|v| px(v.0 as f32)));
    let content_mask = ContentMask { bounds: viewport }.scale(1.);
    let mut scene = Scene::default();
    for bounds in quads {
        scene.insert_primitive(Quad {
            order: 0,
            border_style: Default::default(),
            bounds: bounds.scale(1.),
            content_mask: content_mask.clone(),
            background: Background::from(red()),
            border_color: Default::default(),
            corner_radii: Default::default(),
            border_widths: Default::default(),
            corner_smoothing: 0.,
            clip_shape: 0,
        });
    }
    scene.finish();
    scene
}

/// What it last drew, row by row.
fn read(offscreen: &MetalOffscreen) -> Vec<[f32; 4]> {
    let mut halves = Vec::new();
    offscreen.read(&mut halves);
    halves
        .chunks_exact(4)
        .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]].map(half_to_f32))
        .collect()
}

const RED: [f32; 4] = [1., 0., 0., 1.];
const NONE: [f32; 4] = [0.; 4];

/// What it draws is read back row by row, a pixel at a time: red where
/// the quad covers, the top left quarter, and nothing elsewhere. A frame
/// of nothing drawn after it is cleared first.
#[test]
fn what_it_draws_is_read_back_row_by_row_cleared_first() {
    let mut offscreen = offscreen();
    let quarter = Bounds::new(point(px(0.), px(0.)), size(px(4.), px(2.)));
    let small = frame(8, 4);
    offscreen.render(&scene(small, &[quarter]), small).unwrap();
    let pixels = read(&offscreen);
    assert_eq!(pixels.len(), 8 * 4);
    for (at, pixel) in pixels.iter().enumerate() {
        let (x, y) = (at % 8, at / 8);
        let expected = if x < 4 && y < 2 { RED } else { NONE };
        assert_eq!(*pixel, expected, "{x}, {y}");
    }
    offscreen.render(&scene(small, &[]), small).unwrap();
    assert!(read(&offscreen).iter().all(|pixel| *pixel == NONE));
}

/// A frame of another size is drawn into a texture of its size, its
/// quad where it is in it.
#[test]
fn a_frame_of_another_size_is_drawn_at_its_size() {
    let mut offscreen = offscreen();
    let left = |width| Bounds::new(point(px(0.), px(0.)), size(px(width), px(2.)));
    offscreen
        .render(&scene(frame(8, 4), &[left(4.)]), frame(8, 4))
        .unwrap();
    let wide = frame(16, 2);
    offscreen.render(&scene(wide, &[left(8.)]), wide).unwrap();
    let pixels = read(&offscreen);
    assert_eq!(pixels.len(), 16 * 2);
    for (at, pixel) in pixels.iter().enumerate() {
        let expected = if at % 16 < 8 { RED } else { NONE };
        assert_eq!(*pixel, expected, "{at}");
    }
}

/// Before it draws, it has nothing to read and no texture to give out;
/// once it has, it gives out the one it drew into. It draws nothing into
/// a frame of no size.
#[test]
fn it_gives_out_what_it_drew_and_draws_nothing_into_no_size() {
    let mut offscreen = offscreen();
    assert!(read(&offscreen).is_empty());
    assert!(offscreen.target().is_none());
    assert!(
        offscreen
            .render(&scene(frame(0, 4), &[]), frame(0, 4))
            .is_err()
    );
    assert!(offscreen.target().is_none());
    offscreen
        .render(&scene(frame(8, 4), &[]), frame(8, 4))
        .unwrap();
    assert!(offscreen.target().is_some());
}

/// A scene of more quads than the instance buffer holds is drawn whole,
/// once the buffer has grown to hold them: one quad for each pixel of a
/// frame 256 wide and 128 high, each red.
#[test]
fn a_scene_too_big_for_the_instance_buffer_is_drawn_whole() {
    let mut offscreen = offscreen();
    let big = frame(256, 128);
    let quads: Vec<_> = (0..128)
        .flat_map(|y| {
            (0..256)
                .map(move |x| Bounds::new(point(px(x as f32), px(y as f32)), size(px(1.), px(1.))))
        })
        .collect();
    let before = offscreen.renderer.instance_buffer_pool.lock().buffer_size;
    assert!(quads.len() * std::mem::size_of::<Quad>() > before);
    offscreen.render(&scene(big, &quads), big).unwrap();
    assert!(read(&offscreen).iter().all(|pixel| *pixel == RED));
    assert!(offscreen.renderer.instance_buffer_pool.lock().buffer_size > before);
}

/// A path is drawn where it fills, through the textures paths are drawn
/// in first, made for the frame's size: a red square over the left half of
/// a frame 8 wide and 4 high, and nothing over the right half.
#[test]
fn a_path_is_drawn_where_it_fills() {
    let mut offscreen = offscreen();
    let small = frame(8, 4);
    let mut path = Path::new(point(px(0.), px(0.)));
    path.line_to(point(px(4.), px(0.)));
    path.line_to(point(px(4.), px(4.)));
    path.line_to(point(px(0.), px(4.)));
    path.color = Background::from(red());
    path.content_mask = ContentMask {
        bounds: Bounds::new(point(px(0.), px(0.)), size(px(8.), px(4.))),
    };
    let mut scene = Scene::default();
    scene.insert_primitive(path.scale(1.));
    scene.finish();
    offscreen.render(&scene, small).unwrap();
    for (at, pixel) in read(&offscreen).iter().enumerate() {
        let expected = if at % 8 < 4 { RED } else { NONE };
        let near = pixel
            .iter()
            .zip(expected)
            .all(|(channel, expected)| (channel - expected).abs() < 1. / 255.);
        assert!(near, "{at}: {pixel:?}");
    }
}

/// An image drawn through a projection has its corners rounded in its own
/// plane, its edge smooth; with none rounded, it's drawn whole.
#[test]
fn an_image_turned_in_perspective_keeps_its_round_corners() {
    use crate::test::turned_image;

    for radius in [30., 0.] {
        let mut offscreen = offscreen();
        let scene = turned_image::scene(&*offscreen.sprite_atlas(), radius);
        offscreen.render(&scene, turned_image::FRAME).unwrap();
        turned_image::check(&read(&offscreen), radius);
    }
}

/// An image that covers a sphere is drawn as the view into it: in front,
/// behind, and past the edge of half a sphere.
#[test]
fn an_image_that_covers_a_sphere_is_drawn_as_the_view_into_it() {
    use crate::test::sphere_image;

    for look in &sphere_image::LOOKS {
        let mut offscreen = offscreen();
        let scene = sphere_image::scene(&*offscreen.sprite_atlas(), look);
        offscreen.render(&scene, sphere_image::FRAME).unwrap();
        sphere_image::check(&read(&offscreen), look);
    }
}
