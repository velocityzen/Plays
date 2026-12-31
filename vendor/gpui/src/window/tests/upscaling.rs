//! Plays: an image, and on macOS a surface, painted in a window scaled up
//! as an `Upscaling` says, and how the window says it scaled them up.

#[cfg(target_os = "macos")]
use core_video::pixel_buffer::{CVPixelBuffer, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange};
use image::{Frame, Rgba, RgbaImage};

use super::*;
use crate::{
    ContentTransform, Context, IntoElement, Render, Styled, TestAppContext, VisualTestContext,
    canvas,
};

/// Paints an image 4 pixels square over the whole window, scaled up as
/// `upscaling` says, or with `paint_image`, as gpui paints it, without one.
struct PaintedImage {
    image: Arc<RenderImage>,
    upscaling: Option<Upscaling>,
}

impl Render for PaintedImage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (image, upscaling) = (self.image.clone(), self.upscaling);
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let corners = Corners::default();
                match upscaling {
                    Some(upscaling) => window.paint_image_upscaled(
                        bounds,
                        corners,
                        0.,
                        image,
                        0,
                        false,
                        ContentTransform::IDENTITY,
                        upscaling,
                    ),
                    None => window.paint_image(bounds, corners, image, 0, false),
                }
                .unwrap();
            },
        )
        .size_full()
    }
}

/// A window that drew `PaintedImage` with `upscaling`.
fn image_drawn(upscaling: Option<Upscaling>, cx: &mut TestAppContext) -> VisualTestContext {
    // Red, as images hold their pixels: blue, green, red, alpha.
    let red = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 255, 255]));
    let image = Arc::new(RenderImage::new([Frame::new(red)]));
    let window = cx.add_window(|_, _| PaintedImage { image, upscaling });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx
}

/// The number each image the window drew is scaled up by, as the shaders
/// read it.
fn numbers_drawn(cx: &mut VisualTestContext) -> Vec<u32> {
    cx.update(|window, _| {
        let sprites = &window.rendered_frame.scene.polychrome_sprites;
        sprites.iter().map(|sprite| sprite.upscaling).collect()
    })
}

/// An image is drawn scaled up as it's painted, and one painted as gpui
/// paints it smoothly, and the window says so, with no video frames.
#[crate::test]
fn an_image_is_drawn_scaled_up_as_it_is_painted_and_the_window_says_so(cx: &mut TestAppContext) {
    let painted = [
        (Some(Upscaling::Sharp), Upscaling::Sharp),
        (Some(Upscaling::Nearest), Upscaling::Nearest),
        (Some(Upscaling::Smooth), Upscaling::Smooth),
        (None, Upscaling::Smooth),
    ];
    for (upscaling, drawn) in painted {
        let mut cx = image_drawn(upscaling, cx);
        assert_eq!(numbers_drawn(&mut cx), [drawn as u32], "{upscaling:?}");
        let said = cx.update(|window, _| window.painted_upscalings());
        assert_eq!(said, (vec![], vec![drawn]), "{upscaling:?}");
    }
}

/// An image whose number is none of `Upscaling`'s is said to be scaled up
/// smoothly, as the shaders draw it.
#[crate::test]
fn an_image_numbered_as_no_way_is_said_to_be_scaled_up_smoothly(cx: &mut TestAppContext) {
    let mut cx = image_drawn(Some(Upscaling::Sharp), cx);
    for number in [3, u32::MAX] {
        let said = cx.update(|window, _| {
            window.rendered_frame.scene.polychrome_sprites[0].upscaling = number;
            window.painted_upscalings()
        });
        assert_eq!(said, (vec![], vec![Upscaling::Smooth]), "{number}");
    }
}

/// Paints a surface over the whole window, scaled up as `upscaling` says.
#[cfg(target_os = "macos")]
struct PaintedSurface {
    buffer: CVPixelBuffer,
    upscaling: Upscaling,
}

#[cfg(target_os = "macos")]
impl Render for PaintedSurface {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (buffer, upscaling) = (self.buffer.clone(), self.upscaling);
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let content = ContentTransform::IDENTITY;
                window.paint_surface_with_content(bounds, buffer, content, upscaling)
            },
        )
        .size_full()
    }
}

/// The window says it scaled up a video frame as the frame is painted, with
/// no images.
#[cfg(target_os = "macos")]
#[crate::test]
fn the_window_says_it_scaled_up_a_video_frame_as_it_is_painted(cx: &mut TestAppContext) {
    let format = kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;
    for upscaling in [Upscaling::Nearest, Upscaling::Sharp, Upscaling::Smooth] {
        let buffer = CVPixelBuffer::new(format, 4, 4, None).unwrap();
        let window = cx.add_window(|_, _| PaintedSurface { buffer, upscaling });
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        let said = cx.update(|window, _| window.painted_upscalings());
        assert_eq!(said, (vec![upscaling], vec![]), "{upscaling:?}");
    }
}

/// Paints an image that covers a sphere over the whole window, as `content`'s
/// view into it.
struct PaintedSphere {
    image: Arc<RenderImage>,
    content: crate::Content,
}

impl Render for PaintedSphere {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (image, content) = (self.image.clone(), self.content);
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let corners = Corners::default();
                let upscaling = Upscaling::Sharp;
                window
                    .paint_image_upscaled(bounds, corners, 0., image, 0, false, content, upscaling)
                    .unwrap();
            },
        )
        .size_full()
    }
}

/// An image painted as a view into the sphere it covers names that view, and
/// fills its bounds with it, whatever part of the image the sphere is in.
#[crate::test]
fn an_image_that_covers_a_sphere_is_drawn_as_the_view_it_names(cx: &mut TestAppContext) {
    let content = crate::Content {
        sphere: crate::SphereView {
            forward: [0., 0., 1., 0.],
            mapping: crate::SphereMapping::Fisheye,
            ..Default::default()
        },
        part: ContentTransform {
            across: [0.5, 0.],
            ..ContentTransform::IDENTITY
        },
        ..Default::default()
    };
    let red = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 255, 255]));
    let image = Arc::new(RenderImage::new([Frame::new(red)]));
    let window = cx.add_window(|_, _| PaintedSphere { image, content });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, _| {
        let scene = &window.rendered_frame.scene;
        assert_eq!(scene.spheres, [content]);
        let [sprite] = &scene.polychrome_sprites[..] else {
            panic!("one image");
        };
        assert_eq!(sprite.sphere, 1);
        assert_eq!(sprite.content, ContentTransform::IDENTITY);
        assert_eq!(sprite.upscaling, Upscaling::Sharp as u32);
    });
}
