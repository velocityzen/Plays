//! Labels: a window's (`window.rename`), which its title shows, and a
//! block's (`block.rename`), which its header shows; what the API names
//! either by besides its id. No two windows have the same one, nor two
//! blocks, in whichever windows. A window without one is titled after its
//! block in front, so that the Window menu tells them apart.

use gpui::{App, AppContext, Context, EntityId, SharedString, Window};
use serde_json::json;

use super::{PlayerWindow, PlayerWindowHandle, TITLE};
use crate::app::player_windows;
use crate::ui::components::name_sheet::{NameEvent, NameSheet};

impl PlayerWindow {
    /// Label the window `label`, trimmed, its title showing it; a blank one
    /// takes its label away. Why not, if another window has it.
    pub fn set_label(
        &mut self,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let label = label.trim();
        if self.label_taken(label, cx) {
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
    pub(super) fn update_title(&mut self, window: &mut Window, cx: &App) {
        let title = self.title(cx);
        if title != self.titled {
            window.set_window_title(&title);
            self.titled = title;
        }
    }

    /// Ask what to call the window, in a sheet over it, holding its label.
    pub fn ask_for_label(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let label = self.label.clone();
        self.ask(
            "rename-window",
            "Rename Window",
            label.as_deref(),
            window,
            cx,
            |this, label, cx| {
                if this.label_taken(label, cx) {
                    return Err(format!("Another window is called {label}."));
                }
                this.send("window.rename", json!({"label": label}), cx);
                Ok(())
            },
        );
    }

    /// Ask what to call the block `id`, in a sheet over the window, holding
    /// its label.
    pub fn ask_for_block_label(
        &mut self,
        id: EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(block) = self.blocks.iter().find(|block| block.entity_id() == id) else {
            return;
        };
        let label = block.read(cx).label().map(str::to_owned);
        self.ask(
            "rename-block",
            "Rename Block",
            label.as_deref(),
            window,
            cx,
            move |this, label, cx| {
                if this.block_label_taken(label, id, cx) {
                    return Err(format!("Another block is called {label}."));
                }
                this.send_to_block(id, "block.rename", json!({"label": label}), cx);
                Ok(())
            },
        );
    }

    /// Ask for a name in a sheet `id` titled `title`, holding `name`, and
    /// hand the name typed, trimmed, to `name_it`, which says why it won't
    /// do, the sheet staying up. Focuses the sheet up already, if one is.
    fn ask(
        &mut self,
        id: &'static str,
        title: &'static str,
        name: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
        name_it: impl Fn(&mut Self, &str, &mut Context<Self>) -> Result<(), String> + 'static,
    ) {
        if let Some((sheet, _)) = &self.naming {
            sheet.update(cx, |sheet, cx| sheet.focus(window, cx));
            return;
        }
        let sheet = cx.new(|cx| NameSheet::new(id, title, name, window, cx));
        let subscription =
            cx.subscribe_in(&sheet, window, move |this, sheet, event, window, cx| {
                if let NameEvent::Name(name) = event
                    && let Err(why) = name_it(this, name.trim(), cx)
                {
                    sheet.update(cx, |sheet, cx| sheet.refuse(why, cx));
                    return;
                }
                this.naming = None;
                window.focus(&this.focus_handle);
                cx.notify();
            });
        self.naming = Some((sheet, subscription));
        cx.notify();
    }

    /// Whether another player window is labeled `label`. Blank, none is.
    /// This one, being updated, can't be read, so it isn't among those
    /// looked at.
    fn label_taken(&self, label: &str, cx: &App) -> bool {
        !label.is_empty()
            && player_windows(cx)
                .into_iter()
                .filter_map(|window| PlayerWindowHandle::of(window)?.read(cx).ok())
                .any(|other| other.label.as_deref() == Some(label))
    }

    /// Whether a block but `id`, here or in another window, is labeled
    /// `label`. This window, being updated, can't be read as the others
    /// are, so its blocks are looked at here.
    fn block_label_taken(&self, label: &str, id: EntityId, cx: &App) -> bool {
        self.blocks
            .iter()
            .any(|block| block.entity_id() != id && block.read(cx).label() == Some(label))
            || block_label_taken(label, id, cx)
    }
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
