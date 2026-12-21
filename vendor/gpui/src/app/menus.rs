//! Plays: menu items enabled as the app says, a key equivalent run only
//! where the key would run its action in the key window, and menus set
//! while the menu bar is open set once it closes (see PLAYS.md).

use std::rc::Rc;

use crate::{Action, App};

impl App {
    /// Say whether the menu bar's items can run now: `validate`
    /// answers for the actions it knows, `None` for those it leaves to
    /// [`Self::is_action_available`]. An action handled globally is
    /// otherwise always available, whatever it would act on.
    pub fn validate_menu_actions_with(
        &mut self,
        validate: impl Fn(&dyn Action, &mut Self) -> Option<bool> + 'static,
    ) {
        self.menu_validator = Some(Rc::new(validate));
    }

    /// Whether a menu item for `action` is enabled: as the validator
    /// given [`Self::validate_menu_actions_with`] says, else whether the
    /// action is available.
    pub fn is_menu_action_enabled(&mut self, action: &dyn Action) -> bool {
        let answer = self
            .menu_validator
            .clone()
            .and_then(|validate| validate(action, self));
        answer.unwrap_or_else(|| self.is_action_available(action))
    }

    /// Whether a menu item for `action` runs for its key equivalent,
    /// pressed in the key window: as [`Self::is_menu_action_enabled`]
    /// says, where one of the action's key bindings would run it there,
    /// so that a key goes to the window it's pressed in, as another
    /// window's arrows do. A window with no key context, or none of the
    /// app's, as the Open dialog, has only those for no context in
    /// particular.
    pub fn is_menu_key_enabled(&mut self, action: &dyn Action) -> bool {
        if !self.is_menu_action_enabled(action) {
            return false;
        }
        let contexts = self
            .active_window()
            .and_then(|window| {
                window
                    .update(self, |_, window, _| window.context_stack())
                    .ok()
            })
            .unwrap_or_default();
        let keymap = self.keymap.borrow();
        keymap.bindings_for_action(action).any(|binding| {
            let (found, _) = keymap.bindings_for_input(binding.keystrokes(), &contexts);
            found
                .first()
                .is_some_and(|found| found.action().partial_eq(action))
        })
    }

    /// The menu bar opened, or closed, and is set to the menus last
    /// set while it was open.
    pub(crate) fn app_menu_tracking(&mut self, open: bool) {
        self.app_menu_open = open;
        if !open && let Some(menus) = self.pending_menus.take() {
            self.platform.set_menus(menus, &self.keymap.borrow());
        }
    }
}

#[cfg(test)]
#[path = "tests/menus.rs"]
mod tests;
