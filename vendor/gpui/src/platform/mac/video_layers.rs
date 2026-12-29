//! Plays: videos drawn in layers of their own, in a view under the
//! window's, off the main thread, as each screen refresh comes, so the
//! picture moves on while the main thread is held up, as while a menu
//! opens. Each frame the window draws, the main thread puts each video
//! painted (`Window::paint_video`) where it's painted, and draws it itself
//! where that changed, in step with the window; the window leaves a hole
//! where each shows. Between those, a display link draws each one's frames
//! on a queue of its own as its feed has a new one (see PLAYS.md).

use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use cocoa::appkit::{NSView, NSWindowOrderingMode};
use cocoa::base::{BOOL, NO, YES, id, nil};
use cocoa::foundation::{NSPoint, NSRect, NSSize};
use core_graphics::display::CGDirectDisplayID;
use core_video::pixel_buffer::CVPixelBuffer;
use metal::MetalDrawableRef;
use objc::{class, msg_send, sel, sel_impl};
use parking_lot::Mutex;

use super::display_link::{DisplayLink, instant_of};
use super::metal_renderer::{DrawableAsker, MetalRenderer, is_hdr, window_layer};
use crate::dispatch_sys::dispatch_get_global_queue;
use crate::{
    Bounds, ContentMask, DevicePixels, PaintSurface, Quad, ScaledPixels, Scene, Size, SurfaceLook,
    Video, point, size,
};

/// `QOS_CLASS_USER_INTERACTIVE`: the queue frames are drawn on.
const DRAWING_QOS: isize = 0x21;

/// A window's video layers.
pub(crate) struct VideoLayers {
    state: Arc<Mutex<State>>,
    /// The view they're in, under the window's, once there are any: held
    /// here as well as by the window's content view, which lets go of it
    /// first as the window closes, before the window's state goes and
    /// these with it.
    view: Option<id>,
    /// What draws each one's frames as they're due, and the display it
    /// follows, while there are any and the window shows.
    display_link: Option<(DisplayLink, CGDirectDisplayID)>,
    /// The window stands still, nothing wanting a frame: so does the
    /// display link, as no feed has a new one till something does.
    paused: bool,
}

/// What the main thread and the display link's queue share.
struct State {
    /// Draws them, once there are any.
    renderer: Option<MetalRenderer>,
    layers: Vec<VideoLayer>,
    /// The window is being resized: the main thread draws each frame, in
    /// step with the window's.
    resizing: bool,
    /// When the refresh the display link asks for next shows, as host
    /// time: each frame is picked for then.
    shows: Arc<AtomicU64>,
}

// SAFETY: Metal's objects may be used on any thread, and the layers'
// properties are only set on the main thread; the pixel buffers and the
// renderer's texture cache are CoreFoundation objects, used by one thread
// at a time, under the lock.
unsafe impl Send for State {}

/// One video's layer.
struct VideoLayer {
    key: usize,
    video: Video,
    layer: metal::MetalLayer,
    drawables: DrawableAsker,
    placed: Placed,
    /// The video's surface as last painted.
    painted: PaintSurface,
    /// Drawn where it's placed, as painted: the window leaves a hole for
    /// it.
    shown: bool,
    /// The frame it last drew, by its feed's id; none for the frame it
    /// was painted with.
    drawn: Option<u64>,
}

impl VideoLayers {
    pub(crate) fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                renderer: None,
                layers: Vec::new(),
                resizing: false,
                shows: Arc::new(AtomicU64::new(0)),
            })),
            view: None,
            display_link: None,
            paused: false,
        }
    }

    /// Stop drawing as the display refreshes while the window stands
    /// still, `paused`, or start again.
    pub(crate) fn pause(&mut self, paused: bool) {
        self.paused = paused;
        if let Some((link, _)) = self.display_link.as_mut() {
            let changed = if paused { link.stop() } else { link.start() };
            if let Err(error) = changed {
                log::error!("can't draw videos as the screen refreshes: {error}");
            }
        }
    }

    /// Put each video `scene` paints in a layer of its own in
    /// `content_view`, over `blurred_view` if there's one, under all else,
    /// drawn now where it moved or is
    /// painted otherwise, presented with Core Animation's transaction as
    /// `with_transaction` says; take away those it doesn't paint. Hands back
    /// the keys of those shown, which the window leaves holes for: the
    /// others it draws itself. `viewport` is the window's drawable's size,
    /// `scale` its scale factor, `headroom` the screen's EDR headroom and
    /// `primaries` its primaries; the layers' frames are drawn as `display`
    /// refreshes, none while the window doesn't show.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn place(
        &mut self,
        scene: &Scene,
        content_view: id,
        blurred_view: Option<id>,
        viewport: Size<DevicePixels>,
        scale: f32,
        headroom: f32,
        primaries: hdr::Primaries,
        with_transaction: bool,
        device: &metal::Device,
        display: Option<CGDirectDisplayID>,
    ) -> Vec<usize> {
        let painted: Vec<&PaintSurface> = (scene.surfaces.iter())
            .filter(|surface| surface.video.is_some())
            .collect();
        let state = self.state.clone();
        let mut guard = state.lock();
        if painted.is_empty() && guard.layers.is_empty() {
            drop(guard);
            self.display_link = None;
            return Vec::new();
        }
        let state = &mut *guard;
        state.resizing = with_transaction;
        let renderer = state
            .renderer
            .get_or_insert_with(|| MetalRenderer::for_videos(device.clone()));
        renderer.set_screen(headroom, primaries);
        let view = *self
            .view
            .get_or_insert_with(|| unsafe { new_view(content_view, blurred_view) });
        let height = unsafe { NSView::bounds(view).size.height };

        let mut layers = Vec::new();
        let mut shown = Vec::new();
        unsafe {
            let _: () = msg_send![class!(CATransaction), begin];
            let _: () = msg_send![class!(CATransaction), setDisableActions: YES];
        }
        for surface in painted {
            let Some(video) = surface.video.clone() else {
                continue;
            };
            let key = video.key();
            // The same video painted twice: the window draws the second.
            if layers.iter().any(|layer: &VideoLayer| layer.key == key) {
                continue;
            }
            let Some(placed) = Placed::of(surface, viewport, scale) else {
                continue;
            };
            let at = state.layers.iter().position(|layer| layer.key == key);
            let mut layer = match at {
                Some(at) => state.layers.swap_remove(at),
                None => VideoLayer::new(key, video.clone(), surface, placed, device, view),
            };
            let moved = at.is_none() || layer.placed != placed;
            let changed =
                moved || !drawn_alike(&layer.painted, surface) || layer.video.under != video.under;
            if moved {
                unsafe { layer.put(placed, height) };
            }
            layer.set_hdr(is_hdr(&surface.image_buffer));
            layer.video = video;
            layer.placed = placed;
            layer.painted = surface.clone();
            let redraw = changed || !layer.shown;
            // While the window's resized, its frames too are drawn here.
            if redraw || with_transaction {
                let (id, frame, look) = match layer.video.feed.frame(None) {
                    Some(frame) => (Some(frame.id), frame.image_buffer, frame.look),
                    None => (None, surface.image_buffer.clone(), surface.look.clone()),
                };
                if redraw || id.is_none() || id != layer.drawn {
                    layer.shown = layer.draw(renderer, frame, look, id, with_transaction);
                }
            }
            if layer.shown {
                shown.push(key);
            }
            // One not drawn where it's placed may show a frame drawn where
            // it was, the window drawing the video over it.
            unsafe {
                layer.hide(!layer.shown);
                layer.put_over(layers.len());
            }
            layers.push(layer);
        }
        for gone in state.layers.drain(..) {
            unsafe {
                let _: () = msg_send![&*gone.layer, removeFromSuperlayer];
            }
        }
        unsafe {
            let _: () = msg_send![class!(CATransaction), commit];
        }
        state.layers = layers;
        drop(guard);
        self.follow(display);
        shown
    }

    /// Draw frames as the screen refreshes again, once those a `place` put
    /// `with_transaction` are where they stay.
    pub(crate) fn settle(&mut self) {
        self.state.lock().resizing = false;
    }

    /// Draw the layers' frames as `display` refreshes, while there are
    /// any; none to stop, as while the window doesn't show.
    pub(crate) fn follow(&mut self, display: Option<CGDirectDisplayID>) {
        let any = !self.state.lock().layers.is_empty();
        let Some(display) = display.filter(|_| any) else {
            self.display_link = None;
            return;
        };
        if self
            .display_link
            .as_ref()
            .is_some_and(|(_, following)| *following == display)
        {
            return;
        }
        self.display_link = None;
        let shows = self.state.lock().shows.clone();
        let data = Arc::into_raw(self.state.clone()) as *mut c_void;
        let link = unsafe {
            DisplayLink::on_queue(
                display,
                data,
                draw_due,
                dispatch_get_global_queue(DRAWING_QOS, 0),
                Some(let_go),
                Some(shows),
            )
        };
        match link {
            Ok(mut link) => {
                // While the window stands still, started once it's woken.
                if !self.paused
                    && let Err(error) = link.start()
                {
                    log::error!("can't draw videos as the screen refreshes: {error}");
                }
                self.display_link = Some((link, display));
            }
            Err(error) => {
                // Never called, so never let go of.
                drop(unsafe { Arc::from_raw(data as *const Mutex<State>) });
                log::error!("can't draw videos as the screen refreshes: {error}");
            }
        }
    }
}

impl Drop for VideoLayers {
    fn drop(&mut self) {
        self.display_link = None;
        if let Some(view) = self.view.take() {
            unsafe {
                let _: () = msg_send![view, removeFromSuperview];
                let _: () = msg_send![view, release];
            }
        }
    }
}

/// Draw each layer's frame anew where its feed has a new one, as the
/// screen refreshes, on the display link's queue: the frame for when the
/// refresh shows, as the display link says, as the queue may call a
/// while before it or after.
unsafe extern "C" fn draw_due(data: *mut c_void) {
    let state = unsafe { &*(data as *const Mutex<State>) };
    let mut state = state.lock();
    let State {
        renderer,
        layers,
        resizing,
        shows,
    } = &mut *state;
    let Some(renderer) = renderer.as_mut().filter(|_| !*resizing) else {
        return;
    };
    let shows_at = instant_of(shows.load(Ordering::Relaxed));
    for layer in layers.iter_mut() {
        let Some(frame) = layer.video.feed.frame(shows_at) else {
            continue;
        };
        if layer.drawn == Some(frame.id) {
            continue;
        }
        // Shown already, or shown from now on: the window then leaves a
        // hole for it.
        let drawn = layer.draw(
            renderer,
            frame.image_buffer,
            frame.look,
            Some(frame.id),
            false,
        );
        layer.shown |= drawn;
    }
}

/// Let go of the display link's share of the state, once it's cancelled.
unsafe extern "C" fn let_go(data: *mut c_void) {
    drop(unsafe { Arc::from_raw(data as *const Mutex<State>) });
}

impl VideoLayer {
    fn new(
        key: usize,
        video: Video,
        painted: &PaintSurface,
        placed: Placed,
        device: &metal::Device,
        view: id,
    ) -> Self {
        let layer = window_layer(device);
        unsafe {
            // Put where it's painted, never stretched as the window is.
            let _: () = msg_send![&*layer, setAutoresizingMask: 0u32];
            let _: () = msg_send![&*layer, setNeedsDisplayOnBoundsChange: NO];
            let parent: id = msg_send![view, layer];
            let _: () = msg_send![parent, addSublayer: &*layer];
        }
        Self {
            key,
            video,
            drawables: DrawableAsker::for_layer(layer.clone()),
            layer,
            placed,
            painted: painted.clone(),
            shown: false,
            drawn: None,
        }
    }

    /// Put it where `placed` says in a view `height` points tall.
    unsafe fn put(&self, placed: Placed, height: f64) {
        let frame = placed.frame(height);
        let pixels = NSSize::new(
            f64::from(placed.pixels.size.width.0),
            f64::from(placed.pixels.size.height.0),
        );
        unsafe {
            let _: () = msg_send![&*self.layer, setContentsScale: f64::from(placed.scale)];
            let _: () = msg_send![&*self.layer, setFrame: frame];
            let _: () = msg_send![&*self.layer, setDrawableSize: pixels];
        }
    }

    /// Put it over the `under` layers painted before it, and under those
    /// painted after, whichever was made first.
    unsafe fn put_over(&self, under: usize) {
        let depth = under as f64;
        unsafe {
            let is: f64 = msg_send![&*self.layer, zPosition];
            if is != depth {
                let _: () = msg_send![&*self.layer, setZPosition: depth];
            }
        }
    }

    /// Hide it, or show it.
    unsafe fn hide(&self, hidden: bool) {
        unsafe {
            let is: BOOL = msg_send![&*self.layer, isHidden];
            if (is == YES) != hidden {
                let hidden: BOOL = if hidden { YES } else { NO };
                let _: () = msg_send![&*self.layer, setHidden: hidden];
            }
        }
    }

    /// Have it show HDR, brighter than SDR white, or not.
    fn set_hdr(&self, hdr: bool) {
        if self.layer.wants_extended_dynamic_range_content() != hdr {
            self.layer.set_wants_extended_dynamic_range_content(hdr);
        }
    }

    /// Draw `frame`, the one its feed has as `id` if it gave it, over what
    /// it's drawn over, as painted, and present it, in step with Core
    /// Animation's transaction if `with_transaction`; whether it did, a
    /// drawable coming in time.
    fn draw(
        &mut self,
        renderer: &mut MetalRenderer,
        frame: CVPixelBuffer,
        look: SurfaceLook,
        id: Option<u64>,
        with_transaction: bool,
    ) -> bool {
        let Ok(Some(drawable)) = self.drawables.next() else {
            return false;
        };
        let target = drawable.texture();
        let drawn_size = size(
            DevicePixels(target.width() as i32),
            DevicePixels(target.height() as i32),
        );
        if drawn_size != self.placed.pixels.size {
            // Made before it was put where it is now.
            return false;
        }
        let scene = scene_of(&self.painted, frame, look, &self.placed);
        match renderer.draw_into(&scene, target, drawn_size) {
            Ok(command_buffer) => {
                present(&command_buffer, &drawable, with_transaction);
                self.drawn = id;
                true
            }
            Err(error) => {
                log::error!("failed to draw a video: {error}");
                false
            }
        }
    }
}

fn present(
    command_buffer: &metal::CommandBufferRef,
    drawable: &MetalDrawableRef,
    with_transaction: bool,
) {
    if with_transaction {
        command_buffer.commit();
        command_buffer.wait_until_scheduled();
        drawable.present();
    } else {
        command_buffer.present_drawable(drawable);
        command_buffer.commit();
    }
}

/// The view the layers go in, filling `content_view`, over `blurred_view`,
/// the window's own blur, if it has one, under all else: what's behind the
/// window is blurred over it where there's a hole for that. The caller
/// holds it too, and releases it.
unsafe fn new_view(content_view: id, blurred_view: Option<id>) -> id {
    unsafe {
        let view: id = msg_send![class!(NSView), alloc];
        let view = NSView::initWithFrame_(view, NSView::bounds(content_view));
        view.setWantsLayer(YES);
        // NSViewWidthSizable | NSViewHeightSizable.
        let _: () = msg_send![view, setAutoresizingMask: 2u64 | 16u64];
        let (ordering, relative_to) = match blurred_view {
            Some(blurred_view) => (NSWindowOrderingMode::NSWindowAbove, blurred_view),
            None => (NSWindowOrderingMode::NSWindowBelow, nil),
        };
        let _: () = msg_send![
            content_view,
            addSubview: view
            positioned: ordering
            relativeTo: relative_to
        ];
        view
    }
}

/// Whether `a` and `b` draw a frame alike, but for the frame.
fn drawn_alike(a: &PaintSurface, b: &PaintSurface) -> bool {
    a.bounds == b.bounds
        && a.content_mask == b.content_mask
        && a.content == b.content
        && a.upscaling == b.upscaling
        && a.look == b.look
}

/// Where a video's layer goes: the whole pixels of the window's drawable
/// that it shows in, and the window's scale factor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placed {
    pub pixels: Bounds<DevicePixels>,
    pub scale: f32,
}

impl Placed {
    /// Where a video painted as `surface` goes, in a drawable `viewport`
    /// big at `scale`: over the pixels its bounds within its content mask
    /// cover, rounded out; none if it covers none.
    pub(crate) fn of(
        surface: &PaintSurface,
        viewport: Size<DevicePixels>,
        scale: f32,
    ) -> Option<Self> {
        let shown = surface.bounds.intersect(&surface.content_mask.bounds);
        let left = shown.left().0.floor().max(0.);
        let top = shown.top().0.floor().max(0.);
        let right = shown.right().0.ceil().min(viewport.width.0 as f32);
        let bottom = shown.bottom().0.ceil().min(viewport.height.0 as f32);
        (right > left && bottom > top).then(|| Self {
            pixels: Bounds::new(
                point(DevicePixels(left as i32), DevicePixels(top as i32)),
                size(
                    DevicePixels((right - left) as i32),
                    DevicePixels((bottom - top) as i32),
                ),
            ),
            scale,
        })
    }

    /// Its frame, in points, in a view `height` points tall that counts up
    /// from its bottom.
    pub(crate) fn frame(&self, height: f64) -> NSRect {
        let scale = f64::from(self.scale);
        let pixels = self.pixels;
        let (left, top) = (pixels.origin.x.0 as f64, pixels.origin.y.0 as f64);
        let (width, tall) = (pixels.size.width.0 as f64, pixels.size.height.0 as f64);
        NSRect::new(
            NSPoint::new(left / scale, height - (top + tall) / scale),
            NSSize::new(width / scale, tall / scale),
        )
    }
}

/// What a video's layer draws: `frame`, as `painted` draws its own, over
/// what it's drawn over, moved to where `placed` puts the layer.
pub(crate) fn scene_of(
    painted: &PaintSurface,
    frame: CVPixelBuffer,
    look: SurfaceLook,
    placed: &Placed,
) -> Scene {
    let origin = point(
        ScaledPixels(placed.pixels.origin.x.0 as f32),
        ScaledPixels(placed.pixels.origin.y.0 as f32),
    );
    let moved = |bounds: Bounds<ScaledPixels>| Bounds::new(bounds.origin - origin, bounds.size);
    let content_mask = ContentMask {
        bounds: moved(painted.content_mask.bounds),
    };
    let mut scene = Scene::default();
    let under = painted.video.as_ref().and_then(|video| video.under);
    if let Some(under) = under {
        scene.insert_primitive(Quad {
            order: 0,
            bounds: moved(painted.bounds),
            content_mask: content_mask.clone(),
            background: under,
            border_color: crate::Hsla::transparent_black(),
            corner_radii: Default::default(),
            border_widths: Default::default(),
            border_style: Default::default(),
            corner_smoothing: 0.,
            clip_shape: 0,
        });
    }
    scene.insert_primitive(PaintSurface {
        order: 0,
        bounds: moved(painted.bounds),
        content_mask,
        image_buffer: frame,
        look,
        content: painted.content,
        upscaling: painted.upscaling,
        video: None,
    });
    scene.finish();
    scene
}

#[cfg(test)]
#[path = "tests/video_layers.rs"]
pub(super) mod tests;
