//! Labels: a window's (`window.rename`), which its title shows, and a
//! block's (`block.rename`), which its header shows; what the API names
//! either by besides its id. No two windows have the same one, nor two
//! blocks, in whichever windows. A window without one is titled after its
//! block in front, so that the Window menu tells them apart. A label not
//! given is asked for in a sheet over the window, which its
//! `PlayerWindow` asks for and what draws it holds while it's up
//! (`sheets_view`).

use gpui::{App, Context, EntityId, SharedString, Window};

use crate::app::player_windows;
use crate::player_window::{Ask, PlayerWindow, PlayerWindowEvent, PlayerWindowHandle, TITLE};

impl PlayerWindow {
    /// Label the window `label`, trimmed, its title showing it; a blank one
    /// takes its label away. Why not, if another window has it or none can.
    pub fn set_label(
        &mut self,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let label = label_given(label)?;
        if Self::label_taken(label, cx) {
            return Err(format!("another window is called {label}"));
        }
        self.label = (!label.is_empty()).then(|| label.to_owned());
        self.update_title(window, cx);
        cx.notify();
        Ok(())
    }

    /// What its title bar shows: its label, or else what its block in
    /// front is called, as its top bar calls it, or else, empty, the app's
    /// name.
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

    /// Ask what to call the window, in a sheet over it, holding its label.
    pub fn ask_for_label(&mut self, cx: &mut Context<Self>) {
        cx.emit(PlayerWindowEvent::Ask(Ask::Label));
    }

    /// Ask what to call the block `id`, in a sheet over the window, holding
    /// its label.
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

/// The label `given` for a window or a block, trimmed. Why not, if it has a
/// null character in it: titling a window with one on Wayland panics.
pub fn label_given(given: &str) -> Result<&str, String> {
    if given.contains('\0') {
        return Err("a label can't have a null character in it".into());
    }
    Ok(given.trim())
}

/// Whether a block but `id`, in any player window that can be read, is
/// labeled `label`. Blank, none is, as no block is labeled so.
pub fn block_label_taken(label: &str, id: EntityId, cx: &App) -> bool {
    player_windows(cx)
        .into_iter()
        .filter_map(|window| PlayerWindowHandle::of(window)?.read(cx).ok())
        .flat_map(PlayerWindow::players)
        .any(|block| block.entity_id() != id && block.read(cx).label() == Some(label))
}

#[cfg(test)]
#[path = "tests/naming.rs"]
mod tests;
