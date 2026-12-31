use std::sync::Arc;

use cocoa::foundation::NSArray;

use super::*;
use crate::platform::mac::alone::alone;
use crate::platform::mac::video_layers::tests::{Still, drained, grey_frame, holders, subviews};
use crate::{Background, ContentTransform, px, rgb};

/// The view, `width`x`height` points big.
fn hosted(width: f64, height: f64) -> HostedVideo {
    let hosted = HostedVideo::on_this_thread().unwrap();
    unsafe { NSView::setFrameSize(hosted.view, NSSize::new(width, height)) };
    hosted
}

/// Show `feed`'s frame at `x`, 0, 80x40 points big.
fn show(hosted: &mut HostedVideo, feed: &Arc<Still>, x: f32) {
    drained(|| {
        hosted.show(
            Bounds::new(point(px(x), px(0.)), size(px(80.), px(40.))),
            feed.0.clone(),
            SurfaceLook::default(),
            ContentTransform::IDENTITY,
            Upscaling::Smooth,
            Video {
                feed: feed.clone(),
                under: Some(Background::from(rgb(0))),
            },
        );
    });
}

/// Where the layers of the videos are in the view, in points from the
/// bottom, as Core Animation counts.
fn frames(hosted: &HostedVideo) -> Vec<(f64, f64, f64, f64)> {
    let mut frames = Vec::new();
    drained(|| unsafe {
        let views: id = msg_send![hosted.view, subviews];
        for view in 0..NSArray::count(views) {
            let layer: id = msg_send![NSArray::objectAtIndex(views, view), layer];
            let layers: id = msg_send![layer, sublayers];
            if layers.is_null() {
                continue;
            }
            for at in 0..NSArray::count(layers) {
                let frame: NSRect = msg_send![NSArray::objectAtIndex(layers, at), frame];
                let (origin, size) = (frame.origin, frame.size);
                frames.push((origin.x, origin.y, size.width, size.height));
            }
        }
    });
    frames
}

#[test]
fn a_view_is_only_made_on_the_main_thread() {
    // Tests run on threads of their own.
    assert!(HostedVideo::new().is_none());
}

#[test]
fn a_video_shows_in_the_view_where_its_put_till_its_cleared() {
    if !alone(
        module_path!(),
        "a_video_shows_in_the_view_where_its_put_till_its_cleared",
    ) {
        return;
    }
    let mut hosted = hosted(100., 60.);
    assert_eq!(frames(&hosted), []);
    let feed = Arc::new(Still(grey_frame(16, 16, 128)));

    show(&mut hosted, &feed, 10.);
    assert_eq!(frames(&hosted), [(10., 20., 80., 40.)]);
    show(&mut hosted, &feed, 10.);
    assert_eq!(frames(&hosted), [(10., 20., 80., 40.)], "the same one");
    show(&mut hosted, &feed, 60.);
    assert_eq!(
        frames(&hosted),
        [(60., 20., 40., 40.)],
        "what's past the view's edge is cut off"
    );
    let next = Arc::new(Still(grey_frame(16, 16, 200)));
    show(&mut hosted, &next, 10.);
    assert_eq!(frames(&hosted), [(10., 20., 80., 40.)], "in its place");

    drained(|| hosted.clear());
    assert_eq!(frames(&hosted), []);
    show(&mut hosted, &next, 0.);
    assert_eq!(frames(&hosted), [(0., 20., 80., 40.)], "again");
}

#[test]
fn a_view_without_a_size_shows_nothing() {
    if !alone(module_path!(), "a_view_without_a_size_shows_nothing") {
        return;
    }
    let mut hosted = hosted(0., 0.);
    show(&mut hosted, &Arc::new(Still(grey_frame(16, 16, 128))), 0.);
    assert_eq!(frames(&hosted), []);
}

#[test]
fn the_view_goes_with_its_video_unless_another_holds_it() {
    if !alone(
        module_path!(),
        "the_view_goes_with_its_video_unless_another_holds_it",
    ) {
        return;
    }
    let mut hosted = hosted(100., 60.);
    show(&mut hosted, &Arc::new(Still(grey_frame(16, 16, 128))), 0.);
    let view = hosted.view;
    unsafe {
        let _: id = msg_send![view, retain];
        let held = holders(view);
        assert_eq!(subviews(view), 1);
        drained(|| drop(hosted));
        assert_eq!(holders(view), held - 1);
        assert_eq!(subviews(view), 0, "the video's gone from it");
        let _: () = msg_send![view, release];
    }
}
