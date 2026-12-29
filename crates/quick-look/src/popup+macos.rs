//! Opens a menu of the controls.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSButton, NSControlStateValueOn, NSMenu, NSMenuItem};
use objc2_core_foundation::CGPoint;
use objc2_foundation::NSString;

use crate::menus::{Item, Pick};

/// The space between a button and its menu.
const GAP: f64 = 6.0;

/// Creates a menu with `items`. The tag of each item is its place in the list.
/// When the user picks an item, `target` gets `action` with that item.
pub fn menu(
    items: &[Item],
    target: &AnyObject,
    action: Sel,
    mtm: MainThreadMarker,
) -> Retained<NSMenu> {
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    for (at, item) in items.iter().enumerate() {
        // SAFETY: the target has the action, which takes the item.
        let row = unsafe {
            let row = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(&item.title),
                Some(action),
                &NSString::new(),
            );
            row.setTarget(Some(target));
            row
        };
        row.setTag(at as isize);
        if item.is_picked {
            row.setState(NSControlStateValueOn);
        }
        menu.addItem(&row);
        if item.pick == Pick::Subtitles(None) {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
        }
    }
    menu
}

/// Shows `menu` over `button`, and returns when it closes.
pub fn open(menu: &NSMenu, button: &NSButton) {
    let above = CGPoint::new(0.0, -(menu.size().height + GAP));
    menu.popUpMenuPositioningItem_atLocation_inView(None, above, Some(button));
}
