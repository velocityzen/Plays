//! Plays: the app's icon in the menu bar, beside the clock (see PLAYS.md).

use cocoa::{
    appkit::{NSSquareStatusItemLength, NSStatusBar, NSStatusItem},
    base::{YES, id, nil},
    foundation::{NSInteger, NSSize},
};
use objc::{class, msg_send, rc::StrongPtr, sel, sel_impl};

use super::ns_string;
use crate::app::status_item::STATUS_ICON_SIZE;

/// The icon, taken out of the menu bar as it's dropped.
pub(super) struct NativeStatusItem {
    item: StrongPtr,
    /// The menu it opens.
    menu: StrongPtr,
}

impl NativeStatusItem {
    /// One that opens `menu`, `name` its name and `mask` its icon: how much
    /// of each pixel it covers. With none, it shows its name.
    ///
    /// # Safety
    ///
    /// On the main thread, `menu` an `NSMenu`.
    pub(super) unsafe fn new(name: &str, mask: &[u8], menu: StrongPtr) -> Self {
        unsafe {
            let bar = NSStatusBar::systemStatusBar(nil);
            let item = StrongPtr::retain(bar.statusItemWithLength_(NSSquareStatusItemLength));
            let button = item.button();
            match template_image(mask) {
                Some(image) => {
                    let _: () = msg_send![*image, setAccessibilityDescription: ns_string(name)];
                    let _: () = msg_send![button, setImage: *image];
                }
                None => {
                    // As wide as it needs (NSVariableStatusItemLength).
                    let _: () = msg_send![*item, setLength: -1f64];
                    let _: () = msg_send![button, setTitle: ns_string(name)];
                }
            }
            item.setMenu_(*menu);
            Self { item, menu }
        }
    }

    /// Open `menu` from now on.
    ///
    /// # Safety
    ///
    /// As `new`.
    pub(super) unsafe fn set_menu(&mut self, menu: StrongPtr) {
        unsafe { self.item.setMenu_(*menu) };
        self.menu = menu;
    }

    /// Whether `menu` is the one it opens.
    pub(super) fn opens(&self, menu: id) -> bool {
        *self.menu == menu
    }
}

impl Drop for NativeStatusItem {
    fn drop(&mut self) {
        // SAFETY: only the platform has one, on the main thread.
        unsafe {
            let bar = NSStatusBar::systemStatusBar(nil);
            let _: () = msg_send![bar, removeStatusItem: *self.item];
        }
    }
}

/// An image the menu bar colors itself, `mask` how much of each pixel it
/// covers, `STATUS_ICON_SIZE` across and down, at two pixels a point; none
/// for any other mask.
unsafe fn template_image(mask: &[u8]) -> Option<StrongPtr> {
    let side = STATUS_ICON_SIZE;
    if mask.len() != side * side {
        return None;
    }
    unsafe {
        let planes: *mut *mut u8 = std::ptr::null_mut();
        let bitmap: id = msg_send![class!(NSBitmapImageRep), alloc];
        let bitmap: id = msg_send![bitmap,
            initWithBitmapDataPlanes: planes
            pixelsWide: side as NSInteger
            pixelsHigh: side as NSInteger
            bitsPerSample: 8 as NSInteger
            samplesPerPixel: 4 as NSInteger
            hasAlpha: YES
            isPlanar: cocoa::base::NO
            colorSpaceName: ns_string("NSDeviceRGBColorSpace")
            bytesPerRow: (side * 4) as NSInteger
            bitsPerPixel: 32 as NSInteger
        ];
        if bitmap.is_null() {
            return None;
        }
        let bitmap = StrongPtr::new(bitmap);
        let pixels: *mut u8 = msg_send![*bitmap, bitmapData];
        // Black, and as opaque as it's covered.
        for (at, &covered) in mask.iter().enumerate() {
            let pixel = std::slice::from_raw_parts_mut(pixels.add(at * 4), 4);
            pixel.copy_from_slice(&[0, 0, 0, covered]);
        }
        let points = NSSize::new(side as f64 / 2., side as f64 / 2.);
        let image: id = msg_send![class!(NSImage), alloc];
        let image: id = msg_send![image, initWithSize: points];
        let image = StrongPtr::new(image);
        let _: () = msg_send![*bitmap, setSize: points];
        let _: () = msg_send![*image, addRepresentation: *bitmap];
        let _: () = msg_send![*image, setTemplate: YES];
        Some(image)
    }
}

#[cfg(test)]
#[path = "tests/status_item.rs"]
mod tests;
