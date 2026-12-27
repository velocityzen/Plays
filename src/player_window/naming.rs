//! The labels that the user gives to windows and blocks.
//!
//! A window shows its label in its title (`window.rename`), and a block shows
//! it in its header (`block.rename`). The API accepts a label in place of an
//! id, so two windows cannot have the same label, and neither can two blocks.
//! A window without a label has the title of the block in front.
//!
//! If a command has no label, a sheet over the window asks for it.

use gpui::{App, Context, EntityId, SharedString, Window};

use crate::app::player_windows;
use crate::player_window::{Ask, PlayerWindow, PlayerWindowEvent, PlayerWindowHandle, TITLE};

impl PlayerWindow {
    /// Sets the label of the window, without spaces at the start and the end.
    /// An empty label removes it.
    ///
    /// Returns the reason as text if the label is not valid, or if another
    /// window has it.
    pub fn set_label(
        &mut self,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let label = parse_label(label)?;
        if Self::label_taken(label, cx) {
            return Err(format!("another window is called {label}"));
        }
        self.label = (!label.is_empty()).then(|| label.to_owned());
        self.update_title(window, cx);
        cx.notify();
        Ok(())
    }

    /// Returns the title of the window.
    ///
    /// This is its label, or else the title of the block in front. An empty
    /// window without a label has the name of the app.
    pub fn title(&self, cx: &App) -> SharedString {
        match (&self.label, self.active_block()) {
            (Some(label), _) => label.clone().into(),
            (None, Some(block)) => block.read(cx).header_title(),
            (None, None) => TITLE.into(),
        }
    }

    /// Title its window as `title` says, where that's changed: as it's
    /// drawn, so as its block in front changes, what that plays, or what
    /// either is called.
    pub(in crate::player_window) fn update_title(&mut self, window: &mut Window, cx: &App) {
        let title = self.title(cx);
        if title != self.titled {
            window.set_window_title(&title);
            self.titled = title;
        }
    }

    /// Opens a sheet that asks for the label of the window.
    pub fn ask_for_label(&mut self, cx: &mut Context<Self>) {
        cx.emit(PlayerWindowEvent::Ask(Ask::Label));
    }

    /// Opens a sheet that asks for the label of the block `id`.
    pub fn ask_for_block_label(&mut self, id: EntityId, cx: &mut Context<Self>) {
        cx.emit(PlayerWindowEvent::Ask(Ask::BlockLabel(id)));
    }

    /// Whether another player window is labeled `label`. Blank, none is.
    /// This window, being updated as it's named, can't be read, so it
    /// isn't among those looked at.
    pub(in crate::player_window) fn label_taken(label: &str, cx: &App) -> bool {
        !label.is_empty()
            && player_windows(cx)
                .into_iter()
                .filter_map(|window| PlayerWindowHandle::of(window)?.read(cx).ok())
                .any(|other| other.label.as_deref() == Some(label))
    }

    /// Whether a block but `id`, here or in another window, is labeled
    /// `label`. This window may be being updated, so not read as the
    /// others are: its blocks are looked at here.
    pub(in crate::player_window) fn block_label_taken(
        &self,
        label: &str,
        id: EntityId,
        cx: &App,
    ) -> bool {
        self.blocks
            .iter()
            .any(|block| block.entity_id() != id && block.read(cx).label() == Some(label))
            || block_label_taken(label, id, cx)
    }
}

/// Returns `given` without spaces at the start and the end, if it is a valid
/// label.
///
/// A label cannot have a null character, because a window title with one
/// panics on Wayland. The error is text for the user.
pub fn parse_label(given: &str) -> Result<&str, String> {
    if given.contains('\0') {
        return Err("a label can't have a null character in it".into());
    }
    Ok(given.trim())
}

/// Returns `true` if a block other than `id` has this label, in any player
/// window that can be read. An empty label is never taken.
pub fn block_label_taken(label: &str, id: EntityId, cx: &App) -> bool {
    player_windows(cx)
        .into_iter()
        .filter_map(|window| PlayerWindowHandle::of(window)?.read(cx).ok())
        .flat_map(PlayerWindow::all_blocks)
        .any(|block| block.entity_id() != id && block.read(cx).label() == Some(label))
}

#[cfg(test)]
#[path = "tests/naming.rs"]
mod tests;
