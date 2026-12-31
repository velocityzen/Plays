//! Plays: videos painted in a window, as the window says it painted them.

use std::sync::Arc;

use core_video::pixel_buffer::kCVPixelFormatType_32BGRA;

use super::*;
use crate::{
    ContentMask, ContentTransform, Context, IntoElement, Render, SurfaceLook, TestAppContext, Video, VideoFeed,
    VideoFrame, VisualTestContext, canvas, checkerboard, red, white,
};

/// Hands over no frames.
struct Silent;

impl VideoFeed for Silent {
    fn frame(&self, _shows_at: Option<std::time::Instant>) -> Option<VideoFrame> {
        None
    }
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

fn frame() -> CVPixelBuffer {
    CVPixelBuffer::new(kCVPixelFormatType_32BGRA, 4, 4, None).expect("a frame")
}

/// Paints `feed`'s video at 10 across and 20 down, 40 by 30, over a
/// checkerboard of squares 8 wide, and a frame with no video beside it,
/// both in an element faded to half.
struct Painted {
    feed: Arc<dyn VideoFeed>,
}

impl Render for Painted {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let feed = self.feed.clone();
        crate::Styled::size_full(canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                window.with_element_opacity(Some(0.5), |window| {
                    let mask = Some(ContentMask {
                        bounds: rect(0., 0., 200., 200.),
                    });
                    window.with_content_mask(mask, |window| {
                        let video = Video {
                            feed: feed.clone(),
                            under: Some(checkerboard(white(), red(), px(8.))),
                        };
                        window.paint_video(
                            rect(10., 20., 40., 30.),
                            frame(),
                            SurfaceLook::default(),
                            ContentTransform::IDENTITY,
                            Upscaling::Nearest,
                            video,
                        );
                        window.paint_surface_with_content(
                            rect(60., 20., 40., 30.),
                            frame(),
                            ContentTransform::IDENTITY,
                            Upscaling::Smooth,
                        );
                    })
                })
            },
        ))
    }
}

/// A video is painted as a surface carrying it, in device pixels, and the
/// window says so: where it is in pixels, its feed, and what it's drawn
/// over, faded as its element is and scaled to device pixels. A frame
/// painted with no video isn't one.
#[crate::test]
fn a_video_is_painted_as_a_surface_carrying_it_and_the_window_says_so(cx: &mut TestAppContext) {
    let feed: Arc<dyn VideoFeed> = Arc::new(Silent);
    let key = Arc::as_ptr(&feed) as *const () as usize;
    let window = cx.add_window(|_, _| Painted { feed: feed.clone() });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, _| {
        assert_eq!(window.scale_factor(), 2.);
        let under = checkerboard(white(), red(), px(8.)).opacity(0.5).scale(2.);
        assert_eq!(
            window.painted_videos(),
            [(rect(10., 20., 40., 30.), key, Some(under))]
        );
        let surfaces = &window.rendered_frame.scene.surfaces;
        assert_eq!(surfaces.len(), 2);
        let video = &surfaces[0];
        assert_eq!(video.bounds, rect(10., 20., 40., 30.).scale(2.));
        assert_eq!(
            video.content_mask.bounds,
            rect(0., 0., 200., 200.).scale(2.)
        );
        assert_eq!(video.upscaling, Upscaling::Nearest);
        assert!(surfaces[1].video.is_none());
    });
}

/// A window that painted no video says it painted none.
#[crate::test]
fn a_window_that_painted_no_video_painted_none(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| crate::Empty);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, _| assert_eq!(window.painted_videos(), []));
}
