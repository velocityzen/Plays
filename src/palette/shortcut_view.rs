//! The change of a command's keys in the palette.
//!
//! The user starts it with ⌘Return on a command, or with Change Shortcut in
//! the footer. The palette then lists the keys of the command under a heading.
//! Return or a click removes the selected key. Any other key that the user
//! presses is added. If another command had this key, that command loses it
//! and a note names it. The arrow keys move the selection, and Escape returns
//! to the commands.
//!
//! During the change, the palette itself has the focus, and its key context
//! contains `Recording`. Other key bindings are therefore not active. Settings
//! → Shortcuts works in the same way and saves with the same function
//! (`hotkeys::record`).

use gpui::prelude::*;
use gpui::{Context, Hsla, KeyDownEvent, ScrollStrategy, Window, div};

use super::palette::Changing;
use super::palette_view::{PaletteView, RowParts};
use crate::api::Spec;
use crate::hotkeys::{self, Hotkeys};
use crate::settings::Settings;

impl PaletteView {
    /// List `spec`'s keys, waiting for one to be pressed.
    pub(super) fn start_changing(
        &mut self,
        spec: &'static Spec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keys = hotkeys::keys(spec.id, cx);
        let line = self.palette.start_changing(spec, keys);
        window.focus(&self.focus_handle);
        self.show_line(line, ScrollStrategy::Center, cx);
    }

    /// Back to the commands, the one whose keys changed picked, each row
    /// with its keys as they are now.
    pub(super) fn stop_changing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Saved by now: what's saved is done before the next key comes.
        let hotkeys = Hotkeys::of(cx.global::<Settings>());
        let query = self.input.read(cx).text().to_owned();
        let Some(line) = self
            .palette
            .stop_changing(|command| hotkeys.keys(command).to_vec(), &query)
        else {
            return;
        };
        self.focus(window, cx);
        self.show_line(line, ScrollStrategy::Center, cx);
    }

    /// A key pressed while changing: added to the command's keys, and
    /// picked. A key held down adds nothing more.
    pub(super) fn record(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(spec) = self.palette.changing.as_ref().map(|changing| changing.spec) else {
            return;
        };
        // Handled: on macOS a ⌘ key left unhandled goes on to the menu
        // bar, which would run the command whose key it is (⌘Q would
        // quit). Tests have no menu bar to show it.
        cx.stop_propagation();
        if event.is_held {
            return;
        }
        let (keys, note) = hotkeys::record(spec.id, &event.keystroke, cx);
        let line = self.palette.keys_added(keys, note);
        self.show_line(line, ScrollStrategy::Center, cx);
    }

    /// Take `key` from the command's keys.
    pub(super) fn remove_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(spec) = self.palette.changing.as_ref().map(|changing| changing.spec) else {
            return;
        };
        let keys = hotkeys::unrecord(spec.id, key, cx);
        let line = self.palette.key_removed(keys);
        self.show_line(line, ScrollStrategy::Center, cx);
    }

    /// What a key's row shows: the key, and whether it's one the command
    /// starts out with.
    pub(super) fn key_row(changing: &Changing, index: usize, muted: Hsla) -> RowParts {
        let key = &changing.keys[index];
        let default = hotkeys::is_default(changing.spec.id, key);
        RowParts {
            id: format!("palette-key-{key}").into(),
            check: false,
            label: hotkeys::display(key).into(),
            group: None,
            details: div()
                .flex_none()
                .text_color(muted)
                .when(default, |this| this.child("Default")),
        }
    }
}

#[cfg(test)]
#[path = "tests/shortcut_view.rs"]
mod tests;
