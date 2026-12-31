//! Plays: an image that covers the sphere around the viewer, or a part of
//! it, which each renderer's own tests draw off screen and check.

use std::borrow::Cow;

use crate::{
    AtlasKey, Bounds, Content, ContentMask, Corners, DevicePixels, ImageId, PlatformAtlas,
    PolychromeSprite, Scene, Size, SphereMapping, SphereView, Upscaling, point, px, size,
};

/// The frame it's drawn in, all of it.
pub(crate) const FRAME: Size<DevicePixels> = Size {
    width: DevicePixels(32),
    height: DevicePixels(16),
};

/// A direction to look in, and what shows at the left and at the right of the
/// view.
pub(crate) struct Look {
    forward: [f32; 4],
    across: [f32; 4],
    covers: [f32; 4],
    left: [f32; 4],
    right: [f32; 4],
}

const RED: [f32; 4] = [1., 0., 0., 1.];
const GREEN: [f32; 4] = [0., 1., 0., 1.];
const BLACK: [f32; 4] = [0., 0., 0., 1.];
const WHOLE: [f32; 4] = [0., 0., 1., 1.];

/// The image is red on its left half and green on its right one. In front,
/// they meet that way round, and behind, the other way round. The front half
/// of a sphere has black to its right.
pub(crate) const LOOKS: [Look; 3] = [
    Look {
        forward: [0., 0., 1., 0.],
        across: [1., 0., 0., 0.],
        covers: WHOLE,
        left: RED,
        right: GREEN,
    },
    Look {
        forward: [0., 0., -1., 0.],
        across: [-1., 0., 0., 0.],
        covers: WHOLE,
        left: GREEN,
        right: RED,
    },
    Look {
        forward: [1., 0., 0., 0.],
        across: [0., 0., -1., 0.],
        covers: [0.25, 0., 0.5, 1.],
        left: GREEN,
        right: BLACK,
    },
];

/// The view `look` into the image, over all of the frame.
pub(crate) fn scene(atlas: &dyn PlatformAtlas, look: &Look) -> Scene {
    let side = size(DevicePixels(64), DevicePixels(32));
    // As BGRA.
    let texels: Vec<u8> = (0..64 * 32)
        .flat_map(|at| match at % 64 {
            0..32 => [0, 0, 255, 255],
            _ => [0, 255, 0, 255],
        })
        .collect();
    let key = AtlasKey::Image(crate::assets::RenderImageParams {
        image_id: ImageId(0),
        frame_index: 0,
    });
    let tile = atlas
        .get_or_insert_with(&key, &mut || Ok(Some((side, Cow::Borrowed(&texels)))))
        .unwrap()
        .expect("room for a tile");
    let mut scene = Scene::default();
    // One before it, for another image.
    scene.push_sphere(Content::default());
    let content = Content {
        sphere: SphereView {
            forward: look.forward,
            across: look.across,
            down: [0., 0.5, 0., 0.],
            covers: look.covers,
            mapping: SphereMapping::Equirectangular,
            pad: [0; 3],
        },
        ..Content::default()
    };
    let sphere = scene.push_sphere(content);
    let bounds = Bounds::new(point(px(0.), px(0.)), size(px(32.), px(16.))).scale(1.);
    scene.insert_primitive(PolychromeSprite {
        order: 0,
        clip_shape: 0,
        grayscale: false,
        opacity: 1.,
        bounds,
        content_mask: ContentMask { bounds },
        corner_radii: Corners::all(px(0.)).scale(1.),
        tile,
        corner_smoothing: 0.,
        upscaling: Upscaling::Smooth as u32,
        content: content.corners(),
        projection: 0,
        sphere,
    });
    scene.finish();
    scene
}

/// Check `pixels`, what `scene` drew of `look`: one color up to near its
/// middle, and the other from there.
pub(crate) fn check(pixels: &[[f32; 4]], look: &Look) {
    for (at, pixel) in pixels.iter().enumerate() {
        // A texel is two pixels wide where the colors meet.
        let expected = match at % 32 {
            0..13 => look.left,
            19.. => look.right,
            _ => continue,
        };
        let off = (0..4)
            .map(|c| (pixel[c] - expected[c]).abs())
            .fold(0., f32::max);
        assert!(off < 0.01, "{pixel:?} at {}, {}", at % 32, at / 32);
    }
}
