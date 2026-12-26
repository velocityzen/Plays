//! Plays: a white image with rounded corners, turned about its vertical
//! axis in perspective, which each renderer's own tests draw off screen
//! and check, pixel by pixel.

use std::borrow::Cow;

use crate::{
    AtlasKey, Bounds, ContentMask, ContentTransform, Corners, DevicePixels, ImageId, Pixels,
    PlatformAtlas, PolychromeSprite, Projection, Scene, Size, Upscaling, point, px, size,
};

/// The frame it's drawn in, a pixel to a unit.
pub(crate) const FRAME: Size<DevicePixels> = Size {
    width: DevicePixels(128),
    height: DevicePixels(128),
};
/// Its middle, where it's turned about, and half its side.
const MIDDLE: f64 = 64.;
const HALF: f64 = 50.;
/// How far off it's seen from.
const FAR: f64 = 250.;
/// The cosine and the sine of how far it's turned, 60 degrees.
const TURNED: (f64, f64) = (0.5, 0.866_025_403_784_438_6);

/// The image, its corners circles of `radius`, its right edge the
/// furthest off and its left edge as far off as the frame.
pub(crate) fn scene(atlas: &dyn PlatformAtlas, radius: f32) -> Scene {
    let side = DevicePixels(2 * HALF as i32);
    let key = AtlasKey::Image(crate::assets::RenderImageParams {
        image_id: ImageId(0),
        frame_index: 0,
    });
    let texels = vec![255; (side.0 * side.0 * 4) as usize];
    let tile = atlas
        .get_or_insert_with(&key, &mut || {
            Ok(Some((size(side, side), Cow::Borrowed(&texels))))
        })
        .unwrap()
        .expect("room for a tile");
    let (cos, sin) = TURNED;
    let far = [sin / FAR, 0., 1. + (HALF * sin - MIDDLE * sin) / FAR];
    // Each about the middle, which shows where it is however far off.
    let across = [
        cos + MIDDLE * far[0],
        0.,
        MIDDLE * far[2] - MIDDLE * cos,
    ];
    let down = [MIDDLE * far[0], 1., MIDDLE * far[2] - MIDDLE];
    let mut scene = Scene::default();
    let projection = scene.push_projection(&Projection {
        matrix: [across, down, far].map(|row| row.map(|value| value as f32)),
        ..Projection::IDENTITY
    });
    let square = |from: f64, to: f64| -> Bounds<Pixels> {
        let corner = |at: f64| point(px(at as f32), px(at as f32));
        Bounds::from_corners(corner(from), corner(to))
    };
    scene.insert_primitive(PolychromeSprite {
        order: 0,
        clip_shape: 0,
        grayscale: false,
        opacity: 1.,
        bounds: square(MIDDLE - HALF, MIDDLE + HALF).scale(1.),
        content_mask: ContentMask {
            bounds: square(0., 2. * MIDDLE),
        }
        .scale(1.),
        corner_radii: Corners::all(px(radius)).scale(1.),
        tile,
        corner_smoothing: 0.,
        upscaling: Upscaling::Smooth as u32,
        content: ContentTransform::IDENTITY,
        projection,
        projection_pad: 0,
    });
    scene.finish();
    scene
}

/// Check `pixels`, what `scene` drew: white in the image, its corners cut
/// off as round as they are in its own plane, and nothing past it; and
/// its edge, where it's rounded, smooth.
pub(crate) fn check(pixels: &[[f32; 4]], radius: f32) {
    let (cos, sin) = TURNED;
    let radius = f64::from(radius);
    let (mut inside, mut cut, mut partly) = (0, 0, 0);
    for (at, [.., alpha]) in pixels.iter().enumerate() {
        // Where in the image's plane the pixel's middle is, from its middle.
        let shown = |at: usize| at as f64 + 0.5 - MIDDLE;
        let (x, y) = (shown(at % 128), shown(at / 128));
        let across = x * (1. + HALF * sin / FAR) / (cos - x * sin / FAR);
        let down = y * (1. + (HALF + across) * sin / FAR);
        // How far outside the square it is, and outside its round corners.
        let square = (across.abs() - HALF).max(down.abs() - HALF);
        let [past_x, past_y] = [across, down].map(|at| at.abs() - (HALF - radius));
        let round = if past_x > 0. && past_y > 0. {
            past_x.hypot(past_y) - radius
        } else {
            square
        };
        // A pixel is up to three units of the plane across.
        if round < -4. {
            assert_eq!(*alpha, 1., "in it: {x}, {y}");
            inside += 1;
        } else if round > 4. {
            assert_eq!(*alpha, 0., "past it: {x}, {y}");
            cut += usize::from(square < 0.);
        }
        partly += usize::from(*alpha > 0.05 && *alpha < 0.95);
    }
    assert!(inside > 2000, "{inside}");
    if radius > 0. {
        assert!(cut > 50, "corners cut off: {cut}");
        assert!(partly > 50, "a smooth edge: {partly}");
    }
}
