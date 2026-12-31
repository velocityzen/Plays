//! Plays: a video in a view of an app that draws no gpui window, as in a
//! Quick Look preview: the layer a window gives a video (`video_layers`),
//! in a view of its own (see PLAYS.md).

use std::ffi::c_void;

use cocoa::appkit::{NSView, NSWindow};
use cocoa::base::{BOOL, YES, id, nil};
use cocoa::foundation::{NSPoint, NSRect, NSSize};
use core_graphics::display::CGDirectDisplayID;
use core_video::pixel_buffer::CVPixelBuffer;
use objc::{class, msg_send, sel, sel_impl};

use super::metal_renderer::{default_device, light_of};
use super::video_layers::VideoLayers;
use super::window::display_id_for_screen;
use crate::{
    Bounds, Content, ContentMask, DevicePixels, PaintSurface, Pixels, ScaledPixels, Scene, Size,
    SurfaceLook, Upscaling, Video, point, size,
};

/// A view that shows one video, for programs that draw no gpui window.
///
/// The video looks as in a gpui window: [`Window::paint_video`] and this type
/// draw it in the same way, HDR included. The view draws each frame from the
/// [`VideoFeed`] of the video when the frame is due, outside the main thread.
///
/// The type stays on the main thread, which AppKit needs.
///
/// [`Window::paint_video`]: crate::Window::paint_video
/// [`VideoFeed`]: crate::VideoFeed
pub struct HostedVideo {
    /// The view, held once.
    view: id,
    layers: VideoLayers,
    device: metal::Device,
    /// Where the video was last put, and in how many pixels.
    put: Option<(Bounds<ScaledPixels>, Size<DevicePixels>)>,
}

impl HostedVideo {
    /// Creates the view, without a video.
    ///
    /// Returns `None` outside the main thread, and on a computer without a GPU
    /// that Metal can use.
    pub fn new() -> Option<Self> {
        let on_main: BOOL = unsafe { msg_send![class!(NSThread), isMainThread] };
        (on_main == YES).then(Self::on_this_thread).flatten()
    }

    fn on_this_thread() -> Option<Self> {
        let device = default_device()?;
        let empty = NSRect::new(NSPoint::new(0., 0.), NSSize::new(0., 0.));
        let view = unsafe {
            let view: id = msg_send![class!(NSView), alloc];
            NSView::initWithFrame_(view, empty)
        };
        Some(Self {
            view,
            layers: VideoLayers::new(),
            device,
            put: None,
        })
    }

    /// Returns the view, an `NSView`, to add to the views of the program.
    ///
    /// It is valid as long as this value, or longer if another view holds it.
    pub fn view(&self) -> *mut c_void {
        self.view.cast()
    }

    /// Shows `image_buffer`, the current frame of `video`, at `bounds`.
    ///
    /// The parameters are the ones of [`Window::paint_video`]. The position is
    /// counted from the top left corner of the view, in points. Call this
    /// again when the view changes its size, moves to another window, or shows
    /// on another screen, and when the video looks different. It does little
    /// if nothing changed, so you can also call it regularly.
    ///
    /// If the view is not in a visible window, it draws no frames until the
    /// next call.
    ///
    /// [`Window::paint_video`]: crate::Window::paint_video
    pub fn show(
        &mut self,
        bounds: Bounds<Pixels>,
        image_buffer: CVPixelBuffer,
        look: SurfaceLook,
        content: impl Into<Content>,
        upscaling: Upscaling,
        video: Video,
    ) {
        let on = Screen::of(self.view);
        let points = unsafe { NSView::bounds(self.view).size };
        let viewport = Size {
            width: DevicePixels((points.width * f64::from(on.scale)).ceil() as i32),
            height: DevicePixels((points.height * f64::from(on.scale)).ceil() as i32),
        };
        let bounds = bounds.scale(on.scale);
        let mut scene = Scene::default();
        scene.insert_primitive(PaintSurface {
            order: 0,
            bounds,
            content_mask: ContentMask {
                bounds: Bounds::new(
                    point(ScaledPixels(0.), ScaledPixels(0.)),
                    size(
                        ScaledPixels(viewport.width.0 as f32),
                        ScaledPixels(viewport.height.0 as f32),
                    ),
                ),
            },
            image_buffer,
            look,
            content: content.into(),
            upscaling,
            video: Some(Video {
                under: video.under.map(|under| under.scale(on.scale)),
                ..video
            }),
        });
        scene.finish();
        // Resized, it's drawn in step with the view.
        let put = Some((bounds, viewport));
        let resized = self.put.is_some() && self.put != put;
        self.put = put;
        self.place(&scene, viewport, &on, resized);
    }

    /// Takes the video away. The view is empty until the next call of
    /// [`show`](Self::show).
    pub fn clear(&mut self) {
        self.put = None;
        let nowhere = Screen::default();
        self.place(&Scene::default(), Size::default(), &nowhere, false);
    }

    fn place(&mut self, scene: &Scene, viewport: Size<DevicePixels>, on: &Screen, resized: bool) {
        self.layers.place(
            scene,
            self.view,
            None,
            viewport,
            on.scale,
            on.headroom,
            on.primaries,
            resized,
            &self.device,
            on.display,
        );
        self.layers.settle();
    }
}

impl Drop for HostedVideo {
    fn drop(&mut self) {
        unsafe {
            let _: () = msg_send![self.view, release];
        }
    }
}

/// The screen a view shows on.
struct Screen {
    /// Pixels to a point.
    scale: f32,
    /// How many times brighter than SDR white it goes now.
    headroom: f32,
    primaries: hdr::Primaries,
    /// Its display, while the view's window shows.
    display: Option<CGDirectDisplayID>,
}

impl Default for Screen {
    /// None: the view is in no window.
    fn default() -> Self {
        let (headroom, primaries) = light_of(nil);
        Self {
            scale: 1.,
            headroom,
            primaries,
            display: None,
        }
    }
}

impl Screen {
    fn of(view: id) -> Self {
        let window: id = unsafe { msg_send![view, window] };
        if window.is_null() {
            return Self::default();
        }
        let screen = unsafe { NSWindow::screen(window) };
        let (headroom, primaries) = light_of(screen);
        let shows: BOOL = unsafe { msg_send![window, isVisible] };
        Self {
            scale: unsafe { NSWindow::backingScaleFactor(window) } as f32,
            headroom,
            primaries,
            display: (shows == YES && !screen.is_null())
                .then(|| unsafe { display_id_for_screen(screen) }),
        }
    }
}

#[cfg(test)]
#[path = "tests/hosted_video.rs"]
mod tests;
