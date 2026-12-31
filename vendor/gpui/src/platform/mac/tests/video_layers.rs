use std::sync::Arc;
use std::time::{Duration, Instant};

use cocoa::foundation::NSAutoreleasePool;
use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;
use core_video::pixel_buffer::{
    kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferMetalCompatibilityKey,
    kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
};

use super::*;
use crate::platform::mac::alone::alone;
use crate::platform::mac::metal_renderer::{InstanceBufferPool, read_back};
use crate::{Backdrop, BackdropStyle, Background, ContentTransform, Upscaling, VideoFeed, px, rgb};

/// A `width`×`height` frame on the GPU, grey, as bright as `luma` says, as
/// a decoder hands one over.
pub(crate) fn grey_frame(width: usize, height: usize, luma: u8) -> CVPixelBuffer {
    let key = |key| unsafe { CFString::wrap_under_get_rule(key) };
    let none: CFDictionary<CFString, CFType> = CFDictionary::from_CFType_pairs(&[]);
    let options = CFDictionary::from_CFType_pairs(&[
        (
            key(unsafe { kCVPixelBufferIOSurfacePropertiesKey }),
            none.as_CFType(),
        ),
        (
            key(unsafe { kCVPixelBufferMetalCompatibilityKey }),
            CFBoolean::true_value().as_CFType(),
        ),
    ]);
    let format = kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;
    let buffer = CVPixelBuffer::new(format, width, height, Some(&options)).unwrap();
    assert_eq!(buffer.lock_base_address(0), 0);
    for (plane, value) in [(0, luma), (1, 128)] {
        let rows = buffer.get_height_of_plane(plane);
        let bytes = buffer.get_bytes_per_row_of_plane(plane) * rows;
        unsafe {
            let base = buffer.get_base_address_of_plane(plane) as *mut u8;
            std::slice::from_raw_parts_mut(base, bytes).fill(value);
        }
    }
    buffer.unlock_base_address(0);
    buffer
}

/// Hands over one frame, again and again.
pub(crate) struct Still(pub(crate) CVPixelBuffer);

// SAFETY: a pixel buffer is a CoreFoundation object, retained and released
// atomically; its pixels aren't touched once it's made.
unsafe impl Send for Still {}
// SAFETY: as for `Send`.
unsafe impl Sync for Still {}

impl VideoFeed for Still {
    fn frame(&self, _shows_at: Option<std::time::Instant>) -> Option<crate::VideoFrame> {
        Some(crate::VideoFrame {
            id: 1,
            image_buffer: self.0.clone(),
            look: crate::SurfaceLook::default(),
        })
    }
}

fn device_bounds(x: f32, y: f32, width: f32, height: f32) -> Bounds<ScaledPixels> {
    Bounds::new(
        point(ScaledPixels(x), ScaledPixels(y)),
        size(ScaledPixels(width), ScaledPixels(height)),
    )
}

/// A video's frame `image_buffer` painted at `bounds`, within `mask`, over
/// `under`, its frames from `feed`.
fn painted(
    bounds: Bounds<ScaledPixels>,
    mask: Bounds<ScaledPixels>,
    image_buffer: CVPixelBuffer,
    feed: &Arc<Still>,
    under: Option<Background>,
) -> PaintSurface {
    PaintSurface {
        order: 0,
        bounds,
        content_mask: ContentMask { bounds: mask },
        image_buffer,
        look: crate::SurfaceLook::default(),
        content: ContentTransform::IDENTITY.into(),
        upscaling: Upscaling::Smooth,
        video: Some(Video {
            feed: feed.clone(),
            under,
        }),
    }
}

fn viewport(width: i32, height: i32) -> Size<DevicePixels> {
    size(DevicePixels(width), DevicePixels(height))
}

#[test]
fn a_videos_layer_covers_the_whole_pixels_it_shows_in_counted_in_points_from_the_bottom() {
    let feed = Arc::new(Still(grey_frame(16, 16, 128)));
    let surface = painted(
        device_bounds(10.5, 20.25, 100., 50.),
        device_bounds(0., 30., 1000., 1000.),
        feed.0.clone(),
        &feed,
        None,
    );
    let placed = Placed::of(&surface, viewport(1000, 1000), 2.).unwrap();
    assert_eq!(
        placed.pixels,
        Bounds::new(
            point(DevicePixels(10), DevicePixels(30)),
            size(DevicePixels(101), DevicePixels(41)),
        ),
        "rounded out, within its mask"
    );
    let frame = placed.frame(500.);
    assert_eq!(
        (
            frame.origin.x,
            frame.origin.y,
            frame.size.width,
            frame.size.height
        ),
        (5., 500. - 71. / 2., 50.5, 20.5),
        "in points, up from the view's bottom"
    );

    let past_the_edge = painted(
        device_bounds(-20., 980., 100., 100.),
        device_bounds(-100., -100., 2000., 2000.),
        feed.0.clone(),
        &feed,
        None,
    );
    let placed = Placed::of(&past_the_edge, viewport(1000, 1000), 1.).unwrap();
    assert_eq!(
        placed.pixels,
        Bounds::new(
            point(DevicePixels(0), DevicePixels(980)),
            size(DevicePixels(80), DevicePixels(20)),
        ),
        "within the window's drawable"
    );
}

#[test]
fn a_video_showing_nowhere_has_no_layer() {
    let feed = Arc::new(Still(grey_frame(16, 16, 128)));
    let anywhere = device_bounds(0., 0., 1000., 1000.);
    let nowhere = [
        (device_bounds(10., 10., 0., 50.), anywhere),
        (
            device_bounds(10., 10., 50., 50.),
            device_bounds(100., 100., 10., 10.),
        ),
        (device_bounds(1200., 10., 50., 50.), anywhere),
        (
            device_bounds(-60., -60., 50., 50.),
            device_bounds(-100., -100., 2000., 2000.),
        ),
    ];
    for (bounds, mask) in nowhere {
        let surface = painted(bounds, mask, feed.0.clone(), &feed, None);
        assert_eq!(
            Placed::of(&surface, viewport(1000, 1000), 1.),
            None,
            "{bounds:?} within {mask:?}"
        );
    }
    let surface = painted(anywhere, anywhere, feed.0.clone(), &feed, None);
    assert_eq!(
        Placed::of(&surface, viewport(0, 0), 1.),
        None,
        "no drawable"
    );
}

#[test]
fn a_videos_layer_draws_its_frame_over_what_its_drawn_over_moved_to_where_the_layer_is() {
    let feed = Arc::new(Still(grey_frame(16, 16, 128)));
    let green = Background::from(rgb(0x00ff00));
    let surface = painted(
        device_bounds(10., 20., 100., 50.),
        device_bounds(0., 30., 1000., 1000.),
        feed.0.clone(),
        &feed,
        Some(green),
    );
    let placed = Placed::of(&surface, viewport(1000, 1000), 1.).unwrap();
    let frame = grey_frame(32, 32, 200);
    let scene = scene_of(&surface, frame.clone(), surface.look.clone(), &placed);
    let moved = device_bounds(0., -10., 100., 50.);
    let [under] = &scene.quads[..] else {
        panic!("one quad under it");
    };
    assert_eq!((under.bounds, under.background), (moved, green));
    let [drawn] = &scene.surfaces[..] else {
        panic!("its frame");
    };
    assert_eq!(drawn.bounds, moved);
    assert_eq!(
        drawn.content_mask.bounds,
        device_bounds(-10., 0., 1000., 1000.)
    );
    assert_eq!(drawn.image_buffer.get_width(), 32, "the frame it's given");
    assert!(drawn.video.is_none(), "drawn here, in the layer");

    let bare = PaintSurface {
        video: Some(Video {
            feed: feed.clone(),
            under: None,
        }),
        ..surface
    };
    let scene = scene_of(&bare, frame, bare.look.clone(), &placed);
    assert!(
        scene.quads.is_empty(),
        "nothing under it: what's behind shows"
    );
    assert_eq!(scene.surfaces.len(), 1);
}

/// A frame painted to look another way, as when its video's gamma or tone
/// mapping changes while it's paused, isn't drawn alike: its layer draws
/// it again, as it's given to look.
#[test]
fn a_frame_painted_to_look_another_way_is_drawn_again_as_it_now_looks() {
    let feed = Arc::new(Still(grey_frame(16, 16, 128)));
    let surface = painted(
        device_bounds(10., 20., 100., 50.),
        device_bounds(0., 0., 1000., 1000.),
        feed.0.clone(),
        &feed,
        None,
    );
    assert!(drawn_alike(&surface, &surface.clone()));
    let bent = SurfaceLook {
        gamma: 2.,
        ..surface.look.clone()
    };
    let repainted = PaintSurface {
        look: bent.clone(),
        ..surface.clone()
    };
    assert!(!drawn_alike(&surface, &repainted), "drawn as before");
    let placed = Placed::of(&repainted, viewport(1000, 1000), 1.).unwrap();
    let scene = scene_of(&repainted, feed.0.clone(), bent.clone(), &placed);
    let [drawn] = &scene.surfaces[..] else {
        panic!("its frame");
    };
    assert_eq!(drawn.look, bent);
}

/// `surfaces` drawn over red by a window's renderer, off screen, at a
/// scale of 1, the videos whose feeds are `layered` in layers of their
/// own, then white over `marked`, then `backdrops`; its pixels read back.
fn drawn_by_window(
    size: Size<DevicePixels>,
    surfaces: &[PaintSurface],
    layered: &[&Arc<Still>],
    marked: &[Bounds<ScaledPixels>],
    backdrops: &[Bounds<crate::Pixels>],
) -> Vec<[f32; 4]> {
    let mut renderer = MetalRenderer::new(Arc::new(Mutex::new(InstanceBufferPool::default())));
    renderer.set_layered_videos(
        (layered.iter())
            .map(|feed| Arc::as_ptr(feed) as *const () as usize)
            .collect(),
    );
    let all = device_bounds(0., 0., size.width.0 as f32, size.height.0 as f32);
    let mut scene = Scene::default();
    scene.insert_primitive(Quad {
        order: 0,
        border_style: Default::default(),
        bounds: all,
        content_mask: ContentMask { bounds: all },
        background: rgb(0xff0000).into(),
        border_color: Default::default(),
        corner_radii: Default::default(),
        border_widths: Default::default(),
        corner_smoothing: 0.,
        clip_shape: 0,
    });
    for surface in surfaces {
        scene.insert_primitive(surface.clone());
    }
    for &bounds in marked {
        scene.insert_primitive(Quad {
            order: 0,
            border_style: Default::default(),
            bounds,
            content_mask: ContentMask { bounds: all },
            background: rgb(0xffffff).into(),
            border_color: Default::default(),
            corner_radii: Default::default(),
            border_widths: Default::default(),
            corner_smoothing: 0.,
            clip_shape: 0,
        });
    }
    for bounds in backdrops {
        scene.insert_primitive(Backdrop::new(
            *bounds,
            Default::default(),
            0.,
            BackdropStyle::default(),
            ContentMask {
                bounds: Bounds::new(point(px(0.), px(0.)), size.map(|v| px(v.0 as f32))),
            },
            1.,
            1.,
        ));
    }
    scene.finish();
    read_back(&mut renderer, &scene, size)
}

#[test]
fn a_video_in_a_layer_of_its_own_leaves_a_hole_where_others_are_drawn() {
    let (layered, drawn) = (
        Arc::new(Still(grey_frame(16, 16, 200))),
        Arc::new(Still(grey_frame(16, 16, 200))),
    );
    let all = device_bounds(0., 0., 16., 8.);
    let surfaces = [
        painted(
            device_bounds(0., 0., 8., 8.),
            all,
            layered.0.clone(),
            &layered,
            None,
        ),
        painted(
            device_bounds(8., 0., 8., 8.),
            all,
            drawn.0.clone(),
            &drawn,
            None,
        ),
    ];
    let pixels = drawn_by_window(viewport(16, 8), &surfaces, &[&layered], &[], &[]);
    for row in 0..8 {
        let [.., alpha] = pixels[row * 16 + 3];
        assert_eq!(alpha, 0., "a hole, the layer under it showing");
        let [red, green, blue, alpha] = pixels[row * 16 + 12];
        assert_eq!(alpha, 1.);
        assert!(
            (red - green).abs() < 0.02 && (green - blue).abs() < 0.02,
            "grey, not red"
        );
        assert!(red > 0.5, "drawn here, {red}");
    }
    let none = drawn_by_window(viewport(16, 8), &surfaces, &[], &[], &[]);
    assert!(
        none.iter().all(|[.., alpha]| *alpha == 1.),
        "with no layer for it, it's drawn"
    );
}

#[test]
fn a_backdrop_over_a_video_in_a_layer_of_its_own_shows_the_video_under_it() {
    let video = Arc::new(Still(grey_frame(16, 16, 200)));
    let all = device_bounds(0., 0., 32., 32.);
    let surfaces = [painted(all, all, video.0.clone(), &video, None)];
    let over = Bounds::new(point(px(8.), px(8.)), size(px(16.), px(16.)));
    // What the window draws over the video, under the backdrop: its left
    // half white.
    let marked = [device_bounds(0., 0., 16., 32.)];
    let layered = drawn_by_window(viewport(32, 32), &surfaces, &[&video], &marked, &[over]);
    let drawn = drawn_by_window(viewport(32, 32), &surfaces, &[], &marked, &[over]);
    // Over the video, and over the white; past the backdrop's blur of
    // where they meet.
    for (x, y) in [(22, 16), (9, 16)] {
        let at = y * 32 + x;
        let [red, green, blue, alpha] = layered[at];
        assert_eq!(alpha, 1., "the backdrop's drawn");
        let [want, ..] = drawn[at];
        for channel in [red, green, blue] {
            assert!(
                (channel - want).abs() < 0.03,
                "{x}, {y}: as over the video drawn here: {:?} for {:?}",
                layered[at],
                drawn[at]
            );
        }
    }
    let [.., alpha] = layered[2 * 32 + 30];
    assert_eq!(alpha, 0., "a hole around it");
}

#[test]
fn a_videos_layer_is_drawn_into_its_own_texture() {
    let video = Arc::new(Still(grey_frame(16, 16, 200)));
    let surface = painted(
        device_bounds(0., 0., 8., 8.),
        device_bounds(0., 0., 8., 8.),
        video.0.clone(),
        &video,
        Some(rgb(0x00ff00).into()),
    );
    let placed = Placed::of(&surface, viewport(8, 8), 1.).unwrap();
    let scene = scene_of(&surface, video.0.clone(), surface.look.clone(), &placed);
    let mut renderer = MetalRenderer::for_videos(metal::Device::system_default().unwrap());
    let pixels = read_back(&mut renderer, &scene, placed.pixels.size);
    let [red, green, blue, alpha] = pixels[4 * 8 + 4];
    assert_eq!(alpha, 1.);
    assert!(
        (red - green).abs() < 0.02 && (green - blue).abs() < 0.02,
        "the frame over green"
    );
}

/// Hands over one frame, again and again, noting for when each was asked
/// for.
struct Asked {
    frame: CVPixelBuffer,
    shows_at: Mutex<Vec<Option<Instant>>>,
}

// SAFETY: as for `Still`.
unsafe impl Send for Asked {}
// SAFETY: as for `Still`.
unsafe impl Sync for Asked {}

impl VideoFeed for Asked {
    fn frame(&self, shows_at: Option<Instant>) -> Option<crate::VideoFrame> {
        self.shows_at.lock().push(shows_at);
        Some(crate::VideoFrame {
            id: 1,
            image_buffer: self.frame.clone(),
            look: crate::SurfaceLook::default(),
        })
    }
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CVGetCurrentHostTime() -> u64;
    fn CVGetHostClockFrequency() -> f64;
}

#[test]
fn the_display_links_queue_asks_each_feed_for_the_frame_for_when_the_refresh_shows() {
    let device = metal::Device::system_default().unwrap();
    let feed = Arc::new(Asked {
        frame: grey_frame(8, 8, 128),
        shows_at: Mutex::new(Vec::new()),
    });
    let video = Video {
        feed: feed.clone(),
        under: None,
    };
    let surface = PaintSurface {
        order: 0,
        bounds: device_bounds(0., 0., 8., 8.),
        content_mask: ContentMask {
            bounds: device_bounds(0., 0., 8., 8.),
        },
        image_buffer: feed.frame.clone(),
        look: crate::SurfaceLook::default(),
        content: ContentTransform::IDENTITY.into(),
        upscaling: Upscaling::Smooth,
        video: Some(video.clone()),
    };
    let placed = Placed::of(&surface, viewport(8, 8), 1.).unwrap();
    let layer = window_layer(&device);
    let shows = Arc::new(AtomicU64::new(0));
    // Its frame drawn already: it's asked for, not drawn again.
    let state = Arc::new(Mutex::new(State {
        renderer: Some(MetalRenderer::for_videos(device)),
        layers: vec![VideoLayer {
            key: 0,
            video,
            drawables: DrawableAsker::for_layer(layer.clone()),
            layer,
            placed,
            painted: surface,
            shown: true,
            drawn: Some(1),
        }],
        resizing: false,
        shows: shows.clone(),
    }));
    let data = Arc::as_ptr(&state) as *mut c_void;

    unsafe { draw_due(data) };
    let (now, frequency) = unsafe { (CVGetCurrentHostTime(), CVGetHostClockFrequency()) };
    shows.store(now + (0.016 * frequency) as u64, Ordering::Relaxed);
    let asked = Instant::now();
    unsafe { draw_due(data) };
    let shows_at = feed.shows_at.lock().clone();
    let [unknown, known] = shows_at[..] else {
        panic!("asked once a refresh: {shows_at:?}");
    };
    assert_eq!(unknown, None, "the display link said nothing yet");
    let known = known.expect("the refresh 16 ms on");
    assert!(
        known > asked && known < asked + Duration::from_millis(17),
        "{:?} after asking",
        known - asked
    );
}

/// A view `width` by `height` points, held once, as a window holds its
/// content view.
unsafe fn content_view(width: f64, height: f64) -> id {
    unsafe {
        let view: id = msg_send![class!(NSView), alloc];
        let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(width, height));
        NSView::initWithFrame_(view, frame)
    }
}

/// Do `f`, then let go of what it autoreleased.
pub(crate) fn drained(f: impl FnOnce()) {
    unsafe {
        let pool = NSAutoreleasePool::new(nil);
        f();
        pool.drain();
    }
}

/// How many views are in `view`, their list let go of, as it holds them.
pub(crate) fn subviews(view: id) -> u64 {
    let mut count = 0;
    drained(|| unsafe {
        let subviews: id = msg_send![view, subviews];
        count = msg_send![subviews, count];
    });
    count
}

/// How many hold `object`. Off the main thread, where tests run, AppKit
/// holds each view a few times over and frees none, so only how this
/// changes says anything.
pub(crate) unsafe fn holders(object: id) -> u64 {
    unsafe { msg_send![object, retainCount] }
}

/// `content_view` with the layers' view in it, which this test holds too,
/// to look at it once the layers are gone.
unsafe fn layers_in(content_view: id) -> (VideoLayers, id) {
    let mut layers = VideoLayers::new();
    let mut view = nil;
    drained(|| {
        view = unsafe { new_view(content_view, None) };
        layers.view = Some(view);
        let _: id = unsafe { msg_send![view, retain] };
    });
    (layers, view)
}

/// As a window closes, its content view lets go of its views before the
/// window's state goes, and the layers with it: the layers hold their view
/// too, so it's there for them to take away, and they let go of it as
/// they go.
#[test]
fn the_layers_hold_their_view_till_they_go() {
    if !alone(module_path!(), "the_layers_hold_their_view_till_they_go") {
        return;
    }
    unsafe {
        let content_view = content_view(100., 100.);
        let (layers, view) = layers_in(content_view);
        let held = holders(view);

        // As the content view does to its views as it goes, which it
        // doesn't off the main thread.
        drained(|| {
            let _: () = msg_send![view, removeFromSuperview];
        });
        assert_eq!(holders(view), held - 1, "the content view let go");
        drained(|| drop(layers));
        assert_eq!(
            holders(view),
            held - 2,
            "the layers held it too, and let go"
        );
        let _: () = msg_send![view, release];
        let _: () = msg_send![content_view, release];
    }
}

/// The layers going while the content view stays take their view out of
/// it, and let go of it.
#[test]
fn the_layers_going_first_take_their_view_out_of_the_content_view() {
    if !alone(
        module_path!(),
        "the_layers_going_first_take_their_view_out_of_the_content_view",
    ) {
        return;
    }
    unsafe {
        let content_view = content_view(100., 100.);
        let (layers, view) = layers_in(content_view);
        let held = holders(view);
        assert_eq!(subviews(content_view), 1);

        drained(|| drop(layers));
        assert_eq!(subviews(content_view), 0, "taken out");
        assert_eq!(holders(view), held - 2, "let go of by both");
        let _: () = msg_send![view, release];
        let _: () = msg_send![content_view, release];
    }
}

/// How far up each video's layer is among the others, those with these
/// feeds.
fn depths<const N: usize>(layers: &VideoLayers, feeds: [&Arc<Still>; N]) -> [f64; N] {
    let state = layers.state.lock();
    feeds.map(|feed| {
        let video = Video {
            feed: feed.clone(),
            under: None,
        };
        let key = video.key();
        let layer = (state.layers.iter())
            .find(|layer| layer.key == key)
            .expect("a layer for each video painted");
        unsafe { msg_send![&*layer.layer, zPosition] }
    })
}

/// A video painted over another shows over it, whichever of them was there
/// first: the layers go over one another as they're painted, frame by
/// frame.
#[test]
fn videos_painted_over_one_another_have_their_layers_so() {
    if !alone(
        module_path!(),
        "videos_painted_over_one_another_have_their_layers_so",
    ) {
        return;
    }
    let device = metal::Device::system_default().unwrap();
    let [wide, small, late] = [90, 128, 200].map(|luma| Arc::new(Still(grey_frame(8, 8, luma))));
    let all = device_bounds(0., 0., 64., 64.);
    let corner = device_bounds(32., 32., 32., 32.);
    let place = |layers: &mut VideoLayers, view: id, order: &[(&Arc<Still>, _)]| {
        let mut scene = Scene::default();
        for &(feed, bounds) in order {
            scene.insert_primitive(painted(bounds, all, feed.0.clone(), feed, None));
        }
        scene.finish();
        drained(|| {
            layers.place(
                &scene,
                view,
                None,
                viewport(64, 64),
                1.,
                1.,
                hdr::Primaries::Bt709,
                false,
                &device,
                None,
            );
        });
    };
    unsafe {
        let view = content_view(64., 64.);
        let mut layers = VideoLayers::new();
        // The small one is there first, alone; then one opens under it.
        place(&mut layers, view, &[(&small, corner)]);
        place(&mut layers, view, &[(&wide, all), (&small, corner)]);
        let [under, over] = depths(&layers, [&wide, &small]);
        assert!(under < over, "made later, painted under: {under}, {over}");

        // They change places, with nothing else changed, and back.
        place(&mut layers, view, &[(&small, all), (&wide, corner)]);
        let [under, over] = depths(&layers, [&small, &wide]);
        assert!(under < over, "each in the other's place: {under}, {over}");

        // One more over both.
        let three = [(&small, all), (&wide, corner), (&late, corner)];
        place(&mut layers, view, &three);
        let [first, second, third] = depths(&layers, [&small, &wide, &late]);
        assert!(first < second && second < third);

        // The one in the middle gone, the others stay as painted.
        place(&mut layers, view, &[(&small, all), (&late, corner)]);
        let [under, over] = depths(&layers, [&small, &late]);
        assert!(under < over);

        drained(|| drop(layers));
        let _: () = msg_send![view, release];
    }
}
