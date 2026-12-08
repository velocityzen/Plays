use super::*;

crate::actions!(app_menu_test, [Open, Play]);

/// An action that carries a number, as one for each of several does.
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = app_menu_test, no_json)]
struct Go(usize);

/// A menu of each kind of item.
fn made() -> Menu {
    Menu {
        name: "File".into(),
        items: vec![
            MenuItem::action("Open", Open),
            MenuItem::separator(),
            MenuItem::action("Go", Go(1)).checked(true),
            MenuItem::submenu(Menu {
                name: "Recent".into(),
                items: vec![MenuItem::action("a.mkv", Go(2))],
            }),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::os_action("Copy", Play, OsAction::Copy),
        ],
    }
}

/// Whether `made`'s menu, changed by `change`, isn't the same.
fn differs(change: fn(&mut Menu)) -> bool {
    let mut changed = made();
    change(&mut changed);
    changed != made()
}

#[test]
fn menus_are_the_same_made_the_same_or_copied() {
    let menu = made();
    assert!(menu == made());
    assert!(menu.clone() == menu);
}

#[test]
fn menus_differ_by_any_name_action_mark_or_item() {
    assert!(differs(|menu| menu.name = "Files".into()));
    assert!(differs(
        |menu| menu.items[0] = MenuItem::action("Open…", Open)
    ));
    assert!(differs(
        |menu| menu.items[0] = MenuItem::action("Open", Play)
    ));
    assert!(differs(
        |menu| menu.items[2] = MenuItem::action("Go", Go(3)).checked(true)
    ));
    assert!(differs(|menu| menu.items[2] = MenuItem::action("Go", Go(1))));
    assert!(differs(
        |menu| menu.items[1] = MenuItem::action("Open", Open)
    ));
    assert!(differs(|menu| {
        let MenuItem::Submenu(recent) = &mut menu.items[3] else {
            unreachable!()
        };
        recent.items.clear();
    }));
    assert!(differs(
        |menu| menu.items[4] = MenuItem::os_submenu("Help", SystemMenuType::Services)
    ));
    assert!(differs(
        |menu| menu.items[5] = MenuItem::os_action("Copy", Play, OsAction::Paste)
    ));
    assert!(differs(
        |menu| menu.items[5] = MenuItem::action("Copy", Play)
    ));
    assert!(differs(|menu| {
        menu.items.pop();
    }));
}
