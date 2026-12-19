//! Plays: superellipse corners set on a quad, and an image painted with
//! them in a window.

use image::{Frame, Rgba, RgbaImage};

use super::*;
use crate::{
    Context, IntoElement, Render, ScaledPixels, Styled, TestAppContext, VisualTestContext, canvas,
    fill, point, px, rgb, size,
};

/// A red quad 40 pixels square, its corners not set.
fn quad() -> PaintQuad {
    let bounds = Bounds::new(point(px(0.), px(0.)), size(px(40.), px(40.)));
    fill(bounds, rgb(0xff0000))
}

/// A quad set as a superellipse has the radii given and the smoothing
/// `Styled::superellipse` gives, close to Apple's; one not set is
/// circular.
#[test]
fn a_quad_set_as_a_superellipse_has_its_radii_and_the_styles_smoothing() {
    assert_eq!(quad().corner_smoothing, 0.);
    let superellipse = quad().superellipse(px(8.));
    assert_eq!(superellipse.corner_radii, Corners::all(px(8.)));
    assert_eq!(superellipse.corner_smoothing, 0.6);
    assert_eq!(
        superellipse.corner_smoothing,
        crate::styled::SUPERELLIPSE_SMOOTHING
    );
}

/// A quad's smoothing is kept from 0, circular, to 1, however far past
/// either it's asked for.
#[test]
fn a_quads_smoothing_is_kept_from_circular_to_all() {
    for (asked, kept) in [
        (0., 0.),
        (0.3, 0.3),
        (1., 1.),
        (1.5, 1.),
        (-0.5, 0.),
        (f32::INFINITY, 1.),
        (f32::NEG_INFINITY, 0.),
    ] {
        let smoothing = quad().corner_smoothing(asked).corner_smoothing;
        assert_eq!(smoothing, kept, "asked for {asked}");
    }
}

/// Paints an image over the whole window, its corners rounded 8 pixels,
/// as far superellipses as `smoothing` says.
struct Painted {
    image: Arc<RenderImage>,
    smoothing: f32,
}

impl Render for Painted {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (image, smoothing) = (self.image.clone(), self.smoothing);
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                window
                    .paint_image_with_smoothing(
                        bounds,
                        Corners::all(px(8.)),
                        smoothing,
                        image,
                        0,
                        false,
                    )
                    .unwrap();
            },
        )
        .size_full()
    }
}

/// The images a window painting `Painted` with `smoothing` drew: each
/// one's smoothing, and its corners' radii, in pixels.
fn painted(smoothing: f32, cx: &mut TestAppContext) -> Vec<(f32, Corners<Pixels>)> {
    // Red, as images hold their pixels: blue, green, red, alpha.
    let red = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 255, 255]));
    let image = Arc::new(RenderImage::new([Frame::new(red)]));
    let window = cx.add_window(|_, _| Painted { image, smoothing });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, _| {
        let scale_factor = window.scale_factor();
        let unscale = |radius: ScaledPixels| px(radius.0 / scale_factor);
        let sprites = &window.rendered_frame.scene.polychrome_sprites;
        sprites
            .iter()
            .map(|sprite| {
                let radii = sprite.corner_radii;
                let radii = Corners {
                    top_left: unscale(radii.top_left),
                    top_right: unscale(radii.top_right),
                    bottom_right: unscale(radii.bottom_right),
                    bottom_left: unscale(radii.bottom_left),
                };
                (sprite.corner_smoothing, radii)
            })
            .collect()
    })
}

/// An image painted with smoothing is drawn with that smoothing and its
/// radii, and one painted with none is drawn circular, as `paint_image`
/// paints it.
#[crate::test]
fn an_image_is_drawn_with_the_smoothing_it_is_painted_with(cx: &mut TestAppContext) {
    let radii = Corners::all(px(8.));
    assert_eq!(painted(0.6, cx), vec![(0.6, radii)]);
    assert_eq!(painted(1., cx), vec![(1., radii)]);
    assert_eq!(painted(0., cx), vec![(0., radii)]);
}
