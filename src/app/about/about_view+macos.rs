//! The icon of the app bundle, as Finder shows it.

use std::sync::Arc;

use gpui::{Image, ImageFormat};
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSBitmapImageFileType, NSBitmapImageRep};
use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize};

/// The icon's pixels, taken from the app bundle's, for Retina screens.
const ICON_PIXELS: f64 = 256.;

/// Returns the icon of the app bundle as a PNG image.
///
/// Returns `None` if Plays does not run from an app bundle, because its icon
/// is then the generic one of the system. Also returns `None` outside the main
/// thread, because AppKit is not available there.
pub fn bundle_icon() -> Option<Arc<Image>> {
    let exe = std::env::current_exe().ok()?;
    if !exe.to_string_lossy().contains(".app/Contents/MacOS/") {
        return None;
    }
    let mtm = MainThreadMarker::new()?;
    let icon = NSApplication::sharedApplication(mtm).applicationIconImage()?;
    let mut rect = NSRect::new(NSPoint::ZERO, NSSize::new(ICON_PIXELS, ICON_PIXELS));
    // SAFETY: the rect is ours, and no context or hints are given.
    let image = unsafe { icon.CGImageForProposedRect_context_hints(&mut rect, None, None) }?;
    let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &image);
    // SAFETY: no properties, which are of the right types.
    let data = unsafe {
        rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    // Empty data is no picture.
    let png = data.to_vec();
    (!png.is_empty()).then(|| Arc::new(Image::from_bytes(ImageFormat::Png, png)))
}
