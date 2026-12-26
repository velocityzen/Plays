//! Menu bars built of the items `set_menus` builds, which it sets on the
//! main thread only, AppKit says, so not in a test; and without a
//! `MacPlatform`, two of which made at once abort in macOS's keyboard
//! layouts. And the Dock menu, of the one in a process of its own.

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

crate::actions!(dock_menu_test, [Play, Pause, Quit]);

/// The title, the action's name and the key of each item in `menu`.
fn listed(platform: &MacPlatform, menu: id) -> Vec<(String, &'static str, String)> {
    let text = |text: id| unsafe {
        CStr::from_ptr(text.UTF8String() as *mut c_char)
            .to_string_lossy()
            .into_owned()
    };
    let count: NSInteger = unsafe { msg_send![menu, numberOfItems] };
    (0..count)
        .map(|index| unsafe {
            let item: id = msg_send![menu, itemAtIndex: index];
            let tag: NSInteger = msg_send![item, tag];
            let state = platform.0.lock();
            let action = state.menu_actions.get(tag).map_or("none", |a| a.name());
            let (title, key) = (msg_send![item, title], msg_send![item, keyEquivalent]);
            (text(title), action, text(key))
        })
        .collect()
}

/// The Dock is given the menu as last set, made as it asks. One it has open
/// runs what it shows, whatever the menu is set to meanwhile.
#[test]
fn the_dock_menu_runs_what_it_showed_as_the_dock_asked_for_it() {
    if !alone(
        module_path!(),
        "the_dock_menu_runs_what_it_showed_as_the_dock_asked_for_it",
    ) {
        return;
    }
    let platform = MacPlatform::new(true);
    let keymap = Keymap::new(vec![crate::KeyBinding::new("space", Play, None)]);
    let set = |items| platform.set_dock_menu(items, &keymap);
    let asked = || unsafe { platform.dock_menu(nil) };
    let row = |title: &str, action| (title.to_string(), action, String::new());
    assert!(asked().is_null(), "macOS's own rows alone till it's set");

    set(vec![MenuItem::action("Play", Play)]);
    let open = asked();
    let playing = [row("Play", "dock_menu_test::Play")];
    assert_eq!(listed(&platform, open), playing, "with no key");
    set(vec![
        MenuItem::action("Quit", Quit),
        MenuItem::action("Pause", Pause),
    ]);
    assert_eq!(listed(&platform, open), playing, "still open");
    assert_eq!(
        listed(&platform, asked()),
        [
            row("Quit", "dock_menu_test::Quit"),
            row("Pause", "dock_menu_test::Pause")
        ]
    );
    set(Vec::new());
    assert!(asked().is_null());
}
