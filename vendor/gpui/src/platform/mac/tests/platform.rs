//! Menu bars built of the items `set_menus` builds, which it sets on the
//! main thread only, AppKit says, so not in a test; and without a
//! `MacPlatform`, two of which made at once abort in macOS's keyboard
//! layouts.

use std::sync::Mutex;

use super::*;
use crate::platform::mac::alone::alone;

/// Held by each test of the app's Services menu, which there's one of.
static SERVICES: Mutex<()> = Mutex::new(());

/// A menu bar of one menu, of items as `set_menus` builds them, with a
/// Services item or without.
fn bar(services: bool) -> id {
    let mut items = vec![MenuItem::separator()];
    if services {
        items.push(MenuItem::os_submenu("Services", SystemMenuType::Services));
    }
    let mut actions = MenuActions::default();
    let mut tags = actions.anew(MenuKind::Bar);
    unsafe {
        let menu = NSMenu::new(nil).autorelease();
        for item in &items {
            let built = MacPlatform::create_menu_item(item, nil, &mut tags, &Keymap::default());
            menu.addItem_(built);
        }
        let first = NSMenuItem::new(nil).autorelease();
        first.setSubmenu_(menu);
        let bar = NSMenu::new(nil).autorelease();
        bar.addItem_(first);
        bar
    }
}

/// The app's Services menu, as AppKit has it.
fn the_apps() -> id {
    unsafe {
        let app: id = msg_send![APP_CLASS, sharedApplication];
        msg_send![app, servicesMenu]
    }
}

/// The Services item of the menu bar's first menu, if it has one.
fn services_item(bar: id) -> Option<id> {
    unsafe {
        let first: id = msg_send![bar, itemAtIndex: 0 as NSInteger];
        let menu: id = msg_send![first, submenu];
        let index: NSInteger = msg_send![menu, indexOfItemWithTitle: ns_string("Services")];
        (index >= 0).then(|| msg_send![menu, itemAtIndex: index])
    }
}

/// The menu under the menu bar's Services item, null for none.
fn services_in(bar: id) -> id {
    let item = services_item(bar).expect("a Services item");
    unsafe { msg_send![item, submenu] }
}

#[test]
fn every_menu_bar_built_has_the_services_menu_the_app_has() {
    if !alone(
        module_path!(),
        "every_menu_bar_built_has_the_services_menu_the_app_has",
    ) {
        return;
    }
    let _one = SERVICES.lock().unwrap_or_else(|held| held.into_inner());
    let mut left = bar(true);
    let first = the_apps();
    assert!(!first.is_null(), "the app has one");
    assert_eq!(services_in(left), first);
    for _ in 0..3 {
        let built = bar(true);
        assert_eq!(the_apps(), first, "the app's the same");
        assert_eq!(services_in(built), first, "in the menu bar built");
        assert!(services_in(left).is_null(), "not in the one before");
        left = built;
    }
}

#[test]
fn a_menu_bar_without_services_leaves_it_for_the_next_with_it() {
    if !alone(
        module_path!(),
        "a_menu_bar_without_services_leaves_it_for_the_next_with_it",
    ) {
        return;
    }
    let _one = SERVICES.lock().unwrap_or_else(|held| held.into_inner());
    let with = bar(true);
    let first = the_apps();
    let without = bar(false);
    assert!(services_item(without).is_none());
    assert_eq!(services_in(with), first, "still where it was");
    assert_eq!(the_apps(), first, "the app keeps it");
    let again = bar(true);
    assert_eq!(services_in(again), first, "the same, not another");
}
