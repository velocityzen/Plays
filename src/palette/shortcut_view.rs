//! Changing a command's shortcut in the palette: ⌘Return on its row, or
//! Change Shortcut in the footer. Its keys are listed under a heading,
//! each picked to be removed with Return or a click; any other key pressed
//! is added, taken from a command that had it, which a note names. The
//! arrows move among the keys, and Escape goes back to the commands.
//!
//! While it waits for keys, the palette has the focus and its key context
//! has `Recording`, so keys that work anywhere or in a player stay out of
//! the way, as in Settings → Hotkeys, whose saving it shares
//! (`hotkeys::record`).

use gpui::prelude::*;
use gpui::{Context, Hsla, KeyDownEvent, ScrollStrategy, Window, div};

use super::palette::Changing;
use super::palette_view::{PaletteView, RowParts};
use crate::api::Spec;
use crate::hotkeys;
use crate::settings::Settings;

impl PaletteView {
    /// List `spec`'s keys, waiting for one to be pressed.
    pub(super) fn start_changing(
        &mut self,
        spec: &'static Spec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keys = cx.global::<Settings>().hotkeys.keys(spec.id).to_vec();
        let line = self.palette.start_changing(spec, keys);
        window.focus(&self.focus_handle);
        self.show_line(line, ScrollStrategy::Center, cx);
    }

    /// Back to the commands, the one whose keys changed picked, each row
    /// with its keys as they are now.
    pub(super) fn stop_changing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Saved by now: what's saved is done before the next key comes.
        let hotkeys = cx.global::<Settings>().hotkeys.clone();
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
