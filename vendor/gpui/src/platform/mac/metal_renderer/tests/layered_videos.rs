//! Plays: the holes the window's renderer leaves for videos layers of
//! their own draw, and what those videos are drawn over.

use core_video::pixel_buffer::{CVPixelBuffer, kCVPixelFormatType_32BGRA};

use super::*;
use crate::{
    ContentTransform, Corners, SurfaceLook, Upscaling, Video, VideoFeed, VideoFrame, black,
    checkerboard, red, white,
};

/// Hands over no frames.
struct Silent;

impl VideoFeed for Silent {
    fn frame(&self, _shows_at: Option<std::time::Instant>) -> Option<VideoFrame> {
        None
    }
}

/// A frame drawn in order 7, at 10 across and 20 down, 40 by 30, within
/// what's 100 square, of `video` if any.
fn surface(video: Option<Video>) -> PaintSurface {
    let at = |x: f32, y: f32, width: f32, height: f32| {
        Bounds::new(
            point(ScaledPixels(x), ScaledPixels(y)),
            size(ScaledPixels(width), ScaledPixels(height)),
        )
    };
    PaintSurface {
        order: 7,
        bounds: at(10., 20., 40., 30.),
        content_mask: ContentMask {
            bounds: at(0., 0., 100., 100.),
        },
        image_buffer: CVPixelBuffer::new(kCVPixelFormatType_32BGRA, 4, 4, None).unwrap(),
        look: SurfaceLook::default(),
        content: ContentTransform::IDENTITY.into(),
        upscaling: Upscaling::Smooth,
        video,
    }
}

fn video(feed: &Arc<dyn VideoFeed>, under: Option<crate::Background>) -> Video {
    Video {
        feed: feed.clone(),
        under,
    }
}

/// A video's hole is where its frame shows, in its order, within what it's
/// clipped to, square and clearing it whole; what it's drawn over, if
/// anything, is drawn there too.
#[test]
fn a_videos_hole_is_where_its_frame_shows_and_what_its_drawn_over_is_too() {
    let feed: Arc<dyn VideoFeed> = Arc::new(Silent);
    let under = checkerboard(white(), red(), crate::px(8.));
    let shown = surface(Some(video(&feed, Some(under))));
    let hole = video_hole(&shown);
    assert_eq!(hole.order, 7);
    assert_eq!(hole.bounds, shown.bounds);
    assert_eq!(hole.content_mask, shown.content_mask);
    assert_eq!(hole.background, black().into());
    assert_eq!(hole.corner_radii, Corners::default());
    assert_eq!(hole.clip_shape, 0);
    let drawn_over = video_under(&shown).expect("what it's drawn over");
    assert_eq!(drawn_over.background, under);
    assert_eq!(drawn_over.bounds, shown.bounds);
    assert_eq!(drawn_over.order, 7);
    assert!(video_under(&surface(Some(video(&feed, None)))).is_none());
    assert!(video_under(&surface(None)).is_none());
}

/// A frame is drawn in a layer of its own only if it's of a video the
/// renderer was last told layers of their own draw.
#[test]
fn only_a_frame_of_a_video_layers_draw_is_left_for_its_layer() {
    let ours: Arc<dyn VideoFeed> = Arc::new(Silent);
    let another: Arc<dyn VideoFeed> = Arc::new(Silent);
    let mut renderer = MetalRenderer::for_videos(metal::Device::system_default().unwrap());
    let key = |feed: &Arc<dyn VideoFeed>| video(feed, None).key();
    let (ours_shown, another_shown) = (
        surface(Some(video(&ours, None))),
        surface(Some(video(&another, None))),
    );
    assert!(!renderer.layered(&ours_shown));
    renderer.set_layered_videos(vec![key(&ours)]);
    assert!(renderer.layered(&ours_shown));
    assert!(!renderer.layered(&another_shown));
    assert!(!renderer.layered(&surface(None)));
    renderer.set_layered_videos(vec![key(&another)]);
    assert!(!renderer.layered(&ours_shown));
    assert!(renderer.layered(&another_shown));
}
