use crate::{Action, App, Platform, SharedString};
use util::ResultExt;

/// A menu of the application, either a main menu or a submenu
/// Plays: kept and compared, so the menu bar isn't set again as it is.
#[derive(Clone, PartialEq)]
pub struct Menu {
    /// The name of the menu
    pub name: SharedString,

    /// The items in the menu
    pub items: Vec<MenuItem>,
}

impl Menu {
    /// Create an OwnedMenu from this Menu
    pub fn owned(self) -> OwnedMenu {
        OwnedMenu {
            name: self.name.to_string().into(),
            items: self.items.into_iter().map(|item| item.owned()).collect(),
        }
    }
}

/// OS menus are menus that are recognized by the operating system
/// This allows the operating system to provide specialized items for
/// these menus
/// Plays: kept and compared, as `Menu`.
#[derive(Clone, PartialEq)]
pub struct OsMenu {
    /// The name of the menu
    pub name: SharedString,

    /// The type of menu
    pub menu_type: SystemMenuType,
}

impl OsMenu {
    /// Create an OwnedOsMenu from this OsMenu
    pub fn owned(self) -> OwnedOsMenu {
        OwnedOsMenu {
            name: self.name.to_string().into(),
            menu_type: self.menu_type,
        }
    }
}

/// The type of system menu
#[derive(Copy, Clone, Eq, PartialEq)]
pub enum SystemMenuType {
    /// The 'Services' menu in the Application menu on macOS
    Services,
}

/// The different kinds of items that can be in a menu
pub enum MenuItem {
    /// A separator between items
    Separator,

    /// A submenu
    Submenu(Menu),

    /// A menu, managed by the system (for example, the Services menu on macOS)
    SystemMenu(OsMenu),

    /// An action that can be performed
    Action {
        /// The name of this menu item
        name: SharedString,

        /// the action to perform when this menu item is selected
        action: Box<dyn Action>,

        /// The OS Action that corresponds to this action, if any
        /// See [`OsAction`] for more information
        os_action: Option<OsAction>,

        /// Plays: shown with a check mark, as the one picked of several
        /// (macOS).
        checked: bool,
    },
}

// Plays: kept and compared, as `Menu`; an action as it says it compares.
impl Clone for MenuItem {
    fn clone(&self) -> Self {
        match self {
            MenuItem::Separator => MenuItem::Separator,
            MenuItem::Submenu(menu) => MenuItem::Submenu(menu.clone()),
            MenuItem::SystemMenu(menu) => MenuItem::SystemMenu(menu.clone()),
            MenuItem::Action {
                name,
                action,
                os_action,
                checked,
            } => MenuItem::Action {
                name: name.clone(),
                action: action.boxed_clone(),
                os_action: *os_action,
                checked: *checked,
            },
        }
    }
}

impl PartialEq for MenuItem {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (MenuItem::Separator, MenuItem::Separator) => true,
            (MenuItem::Submenu(menu), MenuItem::Submenu(other)) => menu == other,
            (MenuItem::SystemMenu(menu), MenuItem::SystemMenu(other)) => menu == other,
            (
                MenuItem::Action {
                    name,
                    action,
                    os_action,
                    checked,
                },
                MenuItem::Action {
                    name: other_name,
                    action: other_action,
                    os_action: other_os_action,
                    checked: other_checked,
                },
            ) => {
                name == other_name
                    && action.partial_eq(other_action.as_ref())
                    && os_action == other_os_action
                    && checked == other_checked
            }
            _ => false,
        }
    }
}

/// Plays: the app's icon in the system's menu bar, beside the clock, and the
/// menu it opens (see [`App::set_status_item`]).
#[derive(Clone, PartialEq)]
pub struct StatusItem {
    /// The path of the icon's SVG asset, a square. The menu bar shows it in
    /// its own color, so only how much of each pixel it covers counts.
    pub icon: SharedString,

    /// What it's called, as VoiceOver says it.
    pub name: SharedString,

    /// The items in its menu, which shows none of their keys.
    pub items: Vec<MenuItem>,
}

impl MenuItem {
    /// Creates a new menu item that is a separator
    pub fn separator() -> Self {
        Self::Separator
    }

    /// Creates a new menu item that is a submenu
    pub fn submenu(menu: Menu) -> Self {
        Self::Submenu(menu)
    }

    /// Creates a new submenu that is populated by the OS
    pub fn os_submenu(name: impl Into<SharedString>, menu_type: SystemMenuType) -> Self {
        Self::SystemMenu(OsMenu {
            name: name.into(),
            menu_type,
        })
    }

    /// Creates a new menu item that invokes an action
    pub fn action(name: impl Into<SharedString>, action: impl Action) -> Self {
        Self::Action {
            name: name.into(),
            action: Box::new(action),
            os_action: None,
            checked: false,
        }
    }

    /// Creates a new menu item that invokes an action and has an OS action
    pub fn os_action(
        name: impl Into<SharedString>,
        action: impl Action,
        os_action: OsAction,
    ) -> Self {
        Self::Action {
            name: name.into(),
            action: Box::new(action),
            os_action: Some(os_action),
            checked: false,
        }
    }

    /// Plays: show an action's item with a check mark, as the one picked of
    /// several (macOS). Other items are left as they are.
    pub fn checked(mut self, checked: bool) -> Self {
        if let Self::Action { checked: mark, .. } = &mut self {
            *mark = checked;
        }
        self
    }

    /// Create an OwnedMenuItem from this MenuItem
    pub fn owned(self) -> OwnedMenuItem {
        match self {
            MenuItem::Separator => OwnedMenuItem::Separator,
            MenuItem::Submenu(submenu) => OwnedMenuItem::Submenu(submenu.owned()),
            MenuItem::Action {
                name,
                action,
                os_action,
                checked,
            } => OwnedMenuItem::Action {
                name: name.into(),
                action,
                os_action,
                checked,
            },
            MenuItem::SystemMenu(os_menu) => OwnedMenuItem::SystemMenu(os_menu.owned()),
        }
    }
}

/// OS menus are menus that are recognized by the operating system
/// This allows the operating system to provide specialized items for
/// these menus
#[derive(Clone)]
pub struct OwnedOsMenu {
    /// The name of the menu
    pub name: SharedString,

    /// The type of menu
    pub menu_type: SystemMenuType,
}

/// A menu of the application, either a main menu or a submenu
#[derive(Clone)]
pub struct OwnedMenu {
    /// The name of the menu
    pub name: SharedString,

    /// The items in the menu
    pub items: Vec<OwnedMenuItem>,
}

/// The different kinds of items that can be in a menu
pub enum OwnedMenuItem {
    /// A separator between items
    Separator,

    /// A submenu
    Submenu(OwnedMenu),

    /// A menu, managed by the system (for example, the Services menu on macOS)
    SystemMenu(OwnedOsMenu),

    /// An action that can be performed
    Action {
        /// The name of this menu item
        name: String,

        /// the action to perform when this menu item is selected
        action: Box<dyn Action>,

        /// The OS Action that corresponds to this action, if any
        /// See [`OsAction`] for more information
        os_action: Option<OsAction>,

        /// Plays: shown with a check mark (macOS).
        checked: bool,
    },
}

impl Clone for OwnedMenuItem {
    fn clone(&self) -> Self {
        match self {
            OwnedMenuItem::Separator => OwnedMenuItem::Separator,
            OwnedMenuItem::Submenu(submenu) => OwnedMenuItem::Submenu(submenu.clone()),
            OwnedMenuItem::Action {
                name,
                action,
                os_action,
                checked,
            } => OwnedMenuItem::Action {
                name: name.clone(),
                action: action.boxed_clone(),
                os_action: *os_action,
                checked: *checked,
            },
            OwnedMenuItem::SystemMenu(os_menu) => OwnedMenuItem::SystemMenu(os_menu.clone()),
        }
    }
}

// TODO: As part of the global selections refactor, these should
// be moved to GPUI-provided actions that make this association
// without leaking the platform details to GPUI users

/// OS actions are actions that are recognized by the operating system
/// This allows the operating system to provide specialized behavior for
/// these actions
#[derive(Copy, Clone, Eq, PartialEq)]
pub enum OsAction {
    /// The 'cut' action
    Cut,

    /// The 'copy' action
    Copy,

    /// The 'paste' action
    Paste,

    /// The 'select all' action
    SelectAll,

    /// The 'undo' action
    Undo,

    /// The 'redo' action
    Redo,
}

pub(crate) fn init_app_menus(platform: &dyn Platform, cx: &App) {
    platform.on_will_open_app_menu(Box::new({
        let cx = cx.to_async();
        move || {
            cx.update(|cx| cx.clear_pending_keystrokes()).ok();
        }
    }));

    platform.on_validate_app_menu_command(Box::new({
        let cx = cx.to_async();
        move |action| {
            // Plays: as the app's validator says, if it has one.
            cx.update(|cx| cx.is_menu_action_enabled(action))
                .unwrap_or(false)
        }
    }));

    // Plays: a key equivalent runs only what the key would in the key
    // window.
    platform.on_validate_app_menu_key(Box::new({
        let cx = cx.to_async();
        move |action| {
            cx.update(|cx| cx.is_menu_key_enabled(action))
                .unwrap_or(false)
        }
    }));

    // Plays: menus set while the menu bar is open wait for it to close.
    platform.on_app_menu_tracking(Box::new({
        let cx = cx.to_async();
        move |open| {
            cx.update(|cx| cx.app_menu_tracking(open)).log_err();
        }
    }));

    // Plays: so does the status item's menu.
    platform.on_status_menu_tracking(Box::new({
        let cx = cx.to_async();
        move |open| {
            cx.update(|cx| cx.status_menu_tracking(open)).log_err();
        }
    }));

    platform.on_app_menu_action(Box::new({
        let cx = cx.to_async();
        move |action| {
            cx.update(|cx| cx.dispatch_action(action)).log_err();
        }
    }));
}

// Plays
#[cfg(test)]
#[path = "tests/app_menu.rs"]
mod tests;
