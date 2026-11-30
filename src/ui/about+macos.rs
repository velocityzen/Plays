//! The app bundle's own icon, as Finder shows it.

use std::sync::Arc;

use gpui::Image;

/// The icon's pixels, taken from the app bundle's, for Retina screens.
const ICON_PIXELS: f64 = 256.;

/// The icon of the app bundle Plays runs from, as a PNG; `None` when it
/// runs from elsewhere (a build), whose icon is the system's generic one.
#[allow(unexpected_cfgs)]
pub fn bundle_icon() -> Option<Arc<Image>> {
    use std::ffi::c_void;

    use gpui::ImageFormat;
    use objc::runtime::Object;
    use objc::{class, msg_send, sel, sel_impl};

    #[repr(C)]
    struct NSRect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    }
    const PNG: usize = 4;

    let exe = std::env::current_exe().ok()?;
    if !exe.to_string_lossy().contains(".app/Contents/MacOS/") {
        return None;
    }
    let nil = std::ptr::null_mut::<Object>();
    // SAFETY: AppKit calls on the main thread, each object checked before
    // use; `data`'s bytes are copied before it is released with the pool.
    let png = unsafe {
        let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
        let icon: *mut Object = msg_send![app, applicationIconImage];
        if icon.is_null() {
            return None;
        }
        let mut rect = NSRect {
            x: 0.,
            y: 0.,
            width: ICON_PIXELS,
            height: ICON_PIXELS,
        };
        let image: *const c_void =
            msg_send![icon, CGImageForProposedRect: &mut rect context: nil hints: nil];
        if image.is_null() {
            return None;
        }
        let rep: *mut Object = msg_send![class!(NSBitmapImageRep), alloc];
        let rep: *mut Object = msg_send![rep, initWithCGImage: image];
        if rep.is_null() {
            return None;
        }
        let properties: *mut Object = msg_send![class!(NSDictionary), dictionary];
        let data: *mut Object = msg_send![rep, representationUsingType: PNG properties: properties];
        let png = if data.is_null() {
            None
        } else {
            let length: usize = msg_send![data, length];
            let bytes: *const u8 = msg_send![data, bytes];
            // Empty data may have no bytes at all, and is no picture.
            (length > 0 && !bytes.is_null())
                .then(|| std::slice::from_raw_parts(bytes, length).to_vec())
        };
        let _: () = msg_send![rep, release];
        png?
    };
    Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
}
