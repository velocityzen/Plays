//! Plays: an image, and on macOS a surface, painted in a window turned,
//! mirrored or cropped as a `ContentTransform` says.

#[cfg(target_os = "macos")]
use core_video::pixel_buffer::kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;
use image::{Frame, Rgba, RgbaImage};

use super::*;
use crate::{Context, IntoElement, Render, Styled, TestAppContext, VisualTestContext, canvas};

/// The right half of a picture, turned a quarter clockwise.
const RIGHT_HALF_TURNED: ContentTransform = ContentTransform {
    origin: [0.5, 1.],
    across: [0., -1.],
    down: [0.5, 0.],
};

/// Paints an image over the whole window, as `content` says, or with
/// `paint_image`, as gpui paints it, without one.
struct PaintedImage {
    image: Arc<RenderImage>,
    content: Option<ContentTransform>,
}

impl Render for PaintedImage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (image, content) = (self.image.clone(), self.content);
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let corners = Corners::default();
                match content {
                    Some(content) => window
                        .paint_image_with_content(bounds, corners, 0., image, 0, false, content),
                    None => window.paint_image(bounds, corners, image, 0, false),
                }
                .unwrap();
            },
        )
        .size_full()
    }
}

/// The transform of each image a window painting `PaintedImage` with
/// `content` drew.
fn image_drawn(
    content: Option<ContentTransform>,
    cx: &mut TestAppContext,
) -> Vec<ContentTransform> {
    // Red, as images hold their pixels: blue, green, red, alpha.
    let red = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 255, 255]));
    let image = Arc::new(RenderImage::new([Frame::new(red)]));
    let window = cx.add_window(|_, _| PaintedImage { image, content });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, _| {
        let sprites = &window.rendered_frame.scene.polychrome_sprites;
        sprites.iter().map(|sprite| sprite.content).collect()
    })
}

/// An image is drawn as the transform it's painted with says, and one
/// painted as gpui paints it is drawn whole, as it is.
#[crate::test]
fn an_image_is_drawn_as_its_transform_says(cx: &mut TestAppContext) {
    let identity = ContentTransform::IDENTITY;
    assert_eq!(
        image_drawn(Some(RIGHT_HALF_TURNED), cx),
        vec![RIGHT_HALF_TURNED]
    );
    assert_eq!(image_drawn(Some(identity), cx), vec![identity]);
    assert_eq!(image_drawn(None, cx), vec![identity]);
}

/// Paints a surface over the whole window, as `content` says and scaled
/// up as it says, or with `paint_surface`, as gpui paints it, without one.
#[cfg(target_os = "macos")]
struct PaintedSurface {
    buffer: CVPixelBuffer,
    content: Option<(ContentTransform, Upscaling)>,
}

#[cfg(target_os = "macos")]
impl Render for PaintedSurface {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (buffer, content) = (self.buffer.clone(), self.content);
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| match content {
                Some((content, upscaling)) => {
                    window.paint_surface_with_content(bounds, buffer, content, upscaling)
                }
                None => window.paint_surface(bounds, buffer),
            },
        )
        .size_full()
    }
}

/// The transform and upscaling of each surface a window painting
/// `PaintedSurface` with `content` drew.
#[cfg(target_os = "macos")]
fn surface_drawn(
    content: Option<(ContentTransform, Upscaling)>,
    cx: &mut TestAppContext,
) -> Vec<(ContentTransform, Upscaling)> {
    let format = kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;
    let buffer = CVPixelBuffer::new(format, 4, 4, None).unwrap();
    let window = cx.add_window(|_, _| PaintedSurface { buffer, content });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, _| {
        let surfaces = &window.rendered_frame.scene.surfaces;
        surfaces
            .iter()
            .map(|surface| {
                assert!(!surface.content.is_sphere());
                (surface.content.part, surface.upscaling)
            })
            .collect()
    })
}

/// A surface is drawn as the transform it's painted with says, and scaled
/// up as it says, and one painted as gpui paints it is drawn whole, as it
/// is, scaled up smoothly.
#[cfg(target_os = "macos")]
#[crate::test]
fn a_surface_is_drawn_as_its_transform_and_upscaling_say(cx: &mut TestAppContext) {
    let turned = (RIGHT_HALF_TURNED, Upscaling::Nearest);
    assert_eq!(surface_drawn(Some(turned), cx), vec![turned]);
    let sharp = (ContentTransform::IDENTITY, Upscaling::Sharp);
    assert_eq!(surface_drawn(Some(sharp), cx), vec![sharp]);
    let gpuis = (ContentTransform::IDENTITY, Upscaling::Smooth);
    assert_eq!(surface_drawn(None, cx), vec![gpuis]);
}
