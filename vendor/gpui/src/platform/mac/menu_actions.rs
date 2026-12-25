//! Plays: the actions of the menu bar's items, the Dock menu's and the
//! status item's, which their tags look up. Each menu's are let go of as it's set again, where
//! one list took every menu bar ever set, as Plays sets it whenever what it
//! shows changes.

use crate::Action;
use cocoa::foundation::NSInteger;

/// Which menu: the menu bar, the Dock's, or the status item's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum MenuKind {
    Bar,
    Dock,
    Status,
}

/// The tag of the first of the status item's items.
const STATUS: NSInteger = 1 << 32;

/// The actions of the menu bar's items, tagged from 0, the Dock menu's,
/// tagged from -1 down, and the status item's, tagged from `STATUS`.
#[derive(Default)]
pub(crate) struct MenuActions {
    bar: Vec<Box<dyn Action>>,
    dock: Vec<Box<dyn Action>>,
    status: Vec<Box<dyn Action>>,
}

impl MenuActions {
    /// Tag `kind`'s items anew, as it's set again: the items it had are let
    /// go of, and their tags given to the new ones.
    pub(crate) fn anew(&mut self, kind: MenuKind) -> Tags<'_> {
        let actions = match kind {
            MenuKind::Bar => &mut self.bar,
            MenuKind::Dock => &mut self.dock,
            MenuKind::Status => &mut self.status,
        };
        actions.clear();
        Tags { actions, kind }
    }

    /// The action of the item tagged `tag`.
    pub(crate) fn get(&self, tag: NSInteger) -> Option<&dyn Action> {
        let action = if tag >= STATUS {
            self.status.get(usize::try_from(tag - STATUS).ok()?)
        } else if tag >= 0 {
            self.bar.get(usize::try_from(tag).ok()?)
        } else {
            self.dock.get(usize::try_from(-(tag + 1)).ok()?)
        };
        action.map(|action| action.as_ref())
    }
}

/// The tags of a menu made anew.
pub(crate) struct Tags<'a> {
    actions: &'a mut Vec<Box<dyn Action>>,
    kind: MenuKind,
}

impl Tags<'_> {
    /// The tag of an item running `action`.
    pub(crate) fn tag(&mut self, action: Box<dyn Action>) -> NSInteger {
        let index = self.actions.len() as NSInteger;
        self.actions.push(action);
        match self.kind {
            MenuKind::Bar => index,
            MenuKind::Dock => -index - 1,
            MenuKind::Status => STATUS + index,
        }
    }
}

#[cfg(test)]
#[path = "tests/menu_actions.rs"]
mod tests;
