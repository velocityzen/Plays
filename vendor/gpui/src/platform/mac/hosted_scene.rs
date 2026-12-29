//! Plays: a scene in a view of an app that draws no gpui window, as in a
//! Quick Look preview: what a `ScenePainter` paints, drawn into a view's
//! own layer by the renderer windows draw with (see PLAYS.md).

use std::{ffi::c_void, sync::Arc};

use cocoa::appkit::NSView;
use cocoa::base::{BOOL, NO, YES, id};
use cocoa::foundation::{NSPoint, NSRect, NSSize};
use objc::{class, msg_send, sel, sel_impl};
use parking_lot::Mutex;

use super::metal_renderer::{InstanceBufferPool, MetalRenderer, default_device};
use crate::offscreen::drop_frames;
use crate::{DevicePixels, MacTextSystem, RenderImage, ScenePainter, Size, TextSystem, size};

/// A transparent view that shows what a [`ScenePainter`] paints, for programs
/// that draw no gpui window.
///
/// Text and images look as in a gpui window. The type stays on the main
/// thread, which AppKit needs.
pub struct HostedScene {
    /// The view, held once.
    view: id,
    renderer: MetalRenderer,
    text_system: Arc<TextSystem>,
    /// The size of the layer's drawables.
    drawn: Size<DevicePixels>,
}

impl HostedScene {
    /// Creates the view. It is hidden until the first call of
    /// [`show`](Self::show).
    ///
    /// Returns `None` outside the main thread, and on a computer without a GPU
    /// that Metal can use.
    pub fn new() -> Option<Self> {
        let on_main: BOOL = unsafe { msg_send![class!(NSThread), isMainThread] };
        (on_main == YES).then(Self::on_this_thread).flatten()
    }

    fn on_this_thread() -> Option<Self> {
        // Without one, the renderer ends the program.
        default_device()?;
        let pool = Arc::new(Mutex::new(InstanceBufferPool::default()));
        let renderer = MetalRenderer::new(pool);
        let empty = NSRect::new(NSPoint::new(0., 0.), NSSize::new(0., 0.));
        let view = unsafe {
            let view: id = msg_send![class!(NSView), alloc];
            let view = NSView::initWithFrame_(view, empty);
            // A layer set first is the view's own, as big as the view.
            let _: () = msg_send![view, setLayer: renderer.layer_ptr()];
            let _: () = msg_send![view, setWantsLayer: YES];
            let _: () = msg_send![view, setHidden: YES];
            view
        };
        Some(Self {
            view,
            renderer,
            text_system: Arc::new(TextSystem::new(Arc::new(MacTextSystem::new()))),
            drawn: Size::default(),
        })
    }

    /// Returns the view, an `NSView`, to add to the views of the program.
    ///
    /// It is valid as long as this value, or longer if another view holds it.
    pub fn view(&self) -> *mut c_void {
        self.view.cast()
    }

    /// Returns the text system that lays out the text for this view.
    pub fn text_system(&self) -> &Arc<TextSystem> {
        &self.text_system
    }

    /// Returns the size of the view, in the pixels of its screen.
    pub fn size(&self) -> Size<DevicePixels> {
        let pixels: NSRect = unsafe {
            let bounds = NSView::bounds(self.view);
            msg_send![self.view, convertRectToBacking: bounds]
        };
        let whole = |side: f64| DevicePixels(side.round() as i32);
        size(whole(pixels.size.width), whole(pixels.size.height))
    }

    /// Returns a painter for a scene of the size `size`. One pixel of the
    /// painter is `scale_factor` pixels of the scene.
    ///
    /// The scene fills the view. It is sharp if `size` is the
    /// [`size`](Self::size) of the view.
    pub fn painter(&self, size: Size<DevicePixels>, scale_factor: f32) -> ScenePainter {
        ScenePainter::new(
            self.renderer.sprite_atlas().clone(),
            self.text_system.clone(),
            size,
            scale_factor,
        )
    }

    /// Shows what `painter` painted, in place of the scene before it.
    ///
    /// Returns `false` if the screen does not take a frame now, and the view
    /// stays as it is. Paint the scene again later.
    pub fn show(&mut self, mut painter: ScenePainter) -> bool {
        let size = painter.size;
        if size.width.0 <= 0 || size.height.0 <= 0 {
            self.hide();
            return true;
        }
        painter.scene.finish();
        if self.drawn != size {
            self.renderer.update_drawable_size(size);
            self.drawn = size;
        }
        let shows = self.renderer.draw(&painter.scene);
        if shows {
            let _: () = unsafe { msg_send![self.view, setHidden: NO] };
        }
        shows
    }

    /// Hides the view until the next call of [`show`](Self::show).
    pub fn hide(&mut self) {
        let _: () = unsafe { msg_send![self.view, setHidden: YES] };
    }

    /// Releases the frames of `image`. They are kept from one scene to the
    /// next while the scenes contain them.
    pub fn drop_image(&self, image: &RenderImage) {
        drop_frames(&**self.renderer.sprite_atlas(), image);
    }
}

impl Drop for HostedScene {
    fn drop(&mut self) {
        unsafe {
            let _: () = msg_send![self.view, release];
        }
    }
}

#[cfg(test)]
#[path = "tests/hosted_scene.rs"]
mod tests;
