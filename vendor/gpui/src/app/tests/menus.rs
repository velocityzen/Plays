//! Plays: menu items enabled as the app says, a key equivalent run only
//! where its key would run its action, and menus set while the menu bar is
//! open set once it closes.

use super::*;
use crate as gpui;
use crate::{
    Context, FocusHandle, InteractiveElement, IntoElement, KeyBinding, Menu, Render,
    TestAppContext, Window, div,
};

actions!(menus_test, [Play, Seek, Pause]);

/// A view that sets the key context `context`, focused.
struct Keyed {
    context: &'static str,
    focus: FocusHandle,
}

impl Render for Keyed {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().key_context(self.context).track_focus(&self.focus)
    }
}

/// Each action handled globally, so each is available anywhere.
fn handle_all(cx: &mut App) {
    cx.on_action(|_: &Play, _| {});
    cx.on_action(|_: &Seek, _| {});
    cx.on_action(|_: &Pause, _| {});
}

/// A window in front whose focus sets the key context `context`.
fn key_window(context: &'static str, cx: &mut TestAppContext) {
    let window = cx.add_window(|_, cx| Keyed {
        context,
        focus: cx.focus_handle(),
    });
    window
        .update(cx, |keyed, window, _| {
            window.activate_window();
            window.focus(&keyed.focus);
            window.refresh();
        })
        .unwrap();
    cx.run_until_parked();
}

/// With no validator, a menu item is enabled as its action is available.
#[crate::test]
fn a_menu_item_is_enabled_as_its_action_is_available(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.on_action(|_: &Play, _| {});
        assert!(cx.is_menu_action_enabled(&Play));
        assert!(!cx.is_menu_action_enabled(&Seek), "nothing handles it");
    });
}

/// The validator answers for the actions it knows, whether they're
/// available or not, and leaves the others to whether they're available.
#[crate::test]
fn the_validator_answers_for_the_actions_it_knows(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.on_action(|_: &Play, _| {});
        cx.on_action(|_: &Pause, _| {});
        cx.validate_menu_actions_with(|action, _| {
            if action.partial_eq(&Play) {
                Some(false)
            } else if action.partial_eq(&Seek) {
                Some(true)
            } else {
                None
            }
        });
        assert!(!cx.is_menu_action_enabled(&Play), "available, but not now");
        assert!(cx.is_menu_action_enabled(&Seek), "not handled, but now");
        assert!(cx.is_menu_action_enabled(&Pause), "left to being available");
    });
}

/// A key equivalent runs its item only where one of its action's keys would
/// run it in the key window, and only where the item is enabled.
#[crate::test]
fn a_key_equivalent_runs_where_its_key_would_in_the_key_window(cx: &mut TestAppContext) {
    cx.update(|cx| {
        handle_all(cx);
        cx.bind_keys([
            KeyBinding::new("cmd-p", Play, Some("Player")),
            KeyBinding::new("cmd-s", Seek, None),
            KeyBinding::new("cmd-s", Pause, Some("Player")),
        ]);
        // With no window, only the keys for no context in particular.
        assert!(!cx.is_menu_key_enabled(&Play));
        assert!(cx.is_menu_key_enabled(&Seek));
        assert!(!cx.is_menu_key_enabled(&Pause));
    });

    key_window("Player", cx);
    cx.update(|cx| {
        assert!(cx.is_menu_key_enabled(&Play), "its key runs it here");
        assert!(!cx.is_menu_key_enabled(&Seek), "its key runs another here");
        assert!(cx.is_menu_key_enabled(&Pause));
        cx.validate_menu_actions_with(|action, _| action.partial_eq(&Play).then_some(false));
        assert!(!cx.is_menu_key_enabled(&Play), "not enabled now");
        assert!(cx.is_menu_key_enabled(&Pause));
    });
}

/// In a window of another key context, a key equivalent runs only what its
/// key would there.
#[crate::test]
fn a_key_equivalent_runs_nothing_its_key_would_not_in_the_key_window(cx: &mut TestAppContext) {
    cx.update(|cx| {
        handle_all(cx);
        cx.bind_keys([KeyBinding::new("cmd-p", Play, Some("Player"))]);
    });
    key_window("Settings", cx);
    cx.update(|cx| assert!(!cx.is_menu_key_enabled(&Play)));
}

fn menu(name: &'static str) -> Vec<Menu> {
    vec![Menu {
        name: name.into(),
        items: Vec::new(),
    }]
}

fn shown(cx: &mut TestAppContext) -> Option<Vec<String>> {
    cx.update(|cx| cx.get_menus())
        .map(|menus| menus.iter().map(|menu| menu.name.to_string()).collect())
}

/// Menus set while the menu bar is open are set once it closes, the last
/// of them, and the menu bar opened and closed with none set sets none.
#[crate::test]
fn menus_set_while_the_menu_bar_is_open_are_set_once_it_closes(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_menus(menu("File")));
    assert_eq!(shown(cx), Some(vec!["File".to_string()]));
    assert_eq!(cx.menus_set(), 1);

    cx.simulate_app_menu(true);
    cx.update(|cx| {
        cx.set_menus(menu("Edit"));
        cx.set_menus(menu("View"));
    });
    assert_eq!(shown(cx), Some(vec!["File".to_string()]), "not while open");
    assert_eq!(cx.menus_set(), 1);
    cx.simulate_app_menu(false);
    assert_eq!(
        shown(cx),
        Some(vec!["View".to_string()]),
        "the last, once closed"
    );
    assert_eq!(cx.menus_set(), 2);

    cx.simulate_app_menu(true);
    cx.simulate_app_menu(false);
    assert_eq!(cx.menus_set(), 2, "none set, none to set");
    cx.update(|cx| cx.set_menus(menu("Help")));
    assert_eq!(shown(cx), Some(vec!["Help".to_string()]), "closed, at once");
}
