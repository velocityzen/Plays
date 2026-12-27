//! The Shortcuts pane.
//!
//! It lists all commands that can have shortcuts, in a group for each topic.
//! The search finds a command by its title, its keywords and its keys, in both
//! forms: `cmd-o` and `⌘O`. To add a shortcut, the user clicks + and presses
//! the keys.

use gpui::prelude::*;
use gpui::{AnyElement, Context, Div, KeyDownEvent, SharedString, Stateful, Window, div};

use super::form::{Group, group, reset, row};
use super::{Pane, SettingsView};
use crate::api::commands::NAMESPACES;
use crate::hotkeys::{self, Hotkeys};
use crate::settings::Settings;
use crate::settings::fields::setting;
use ui::components::{Button, ComponentSize, ControlFrame, Icon, Sizable};
use ui::focus;
use ui::theme::settings::{HOTKEY_KEYS_MAX_WIDTH, SHORTCUTS_COLOR};
use ui::theme::{Theme, radius};

pub(super) struct ShortcutsPane;

/// Waiting for keys to add as a shortcut, and what the last ones did.
#[derive(Default)]
pub(super) struct Recording {
    /// The command whose next keystroke becomes one of its shortcuts.
    command: Option<&'static str>,
    /// What the last shortcut recorded did to another command.
    note: Option<(&'static str, SharedString)>,
}

impl Recording {
    /// Whether it waits for keys, which keys that work anywhere then leave
    /// to it.
    pub(super) fn is_on(&self) -> bool {
        self.command.is_some()
    }
}

impl Pane for ShortcutsPane {
    fn name(&self) -> &'static str {
        "Shortcuts"
    }

    fn icon(&self) -> &'static str {
        "keyboard"
    }

    fn color(&self) -> u32 {
        SHORTCUTS_COLOR
    }

    /// The row that resets them all, then a group of commands for each
    /// namespace.
    fn content(
        &self,
        view: &mut SettingsView,
        s: &Settings,
        theme: &Theme,
        _: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Vec<Group> {
        let mut groups = vec![group(
            None,
            vec![
                row(
                    "Reset all shortcuts",
                    Some("To add a shortcut to a command, click + and press its keys".into()),
                    Button::new("reset-shortcuts", "Reset")
                        .on_click(|_, _, cx| reset(&setting::HOTKEYS, cx)),
                )
                .found_by(["hotkeys", "default"]),
            ],
        )];
        let now = Hotkeys::of(s);
        for (namespace, title) in NAMESPACES {
            let rows = hotkeys::commands()
                .filter(|spec| spec.namespace() == namespace)
                .map(|spec| {
                    let note = view
                        .recording
                        .note
                        .as_ref()
                        .filter(|(noted, _)| *noted == spec.id)
                        .map(|(_, note)| note.clone());
                    let keys = now.keys(spec.id);
                    let shown = keys.iter().map(|key| hotkeys::display(key));
                    row(spec.title, note, key_chips(view, spec.id, keys, theme, cx))
                        .found_by(spec.keywords.iter().copied())
                        .found_by(keys.iter().cloned())
                        .found_by(shown)
                })
                .collect();
            groups.push(group(Some(title), rows));
        }
        groups
    }

    /// While waiting for a shortcut, the keys pressed become it, those that
    /// work anywhere (⌘O and so on) too, which then stay out of the way
    /// (the key context has `Recording`), and Escape cancels.
    fn key_down(
        &self,
        view: &mut SettingsView,
        event: &KeyDownEvent,
        cx: &mut Context<SettingsView>,
    ) {
        let pressed = &event.keystroke;
        let escape = pressed.key == "escape" && !pressed.modifiers.modified();
        let Some(command) = view.recording.command else {
            return;
        };
        cx.stop_propagation();
        if event.is_held {
            return;
        }
        if escape {
            view.recording.command = None;
            cx.notify();
            return;
        }
        let (_, note) = hotkeys::record(command, pressed, cx);
        view.recording.note = note.map(|note| (command, SharedString::from(note)));
        view.recording.command = None;
        cx.notify();
    }

    fn leave(&self, view: &mut SettingsView) {
        view.recording.command = None;
    }
}

/// A command's keys, each with a button to remove it, and a button to add
/// one (or a prompt while waiting for it).
fn key_chips(
    view: &SettingsView,
    command: &'static str,
    keys: &[String],
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let chip = |id: SharedString| {
        div()
            .id(id)
            .control_frame(ComponentSize::Medium)
            .flex_none()
            .gap_1()
    };
    let recording = view.recording.command == Some(command);
    // The chip that adds a key and the one waiting for it are one tab
    // stop, the keys staying there while it waits and after.
    let corner = ComponentSize::Medium.pick(radius::CONTROL);
    let stop = |chip: Stateful<Div>| {
        focus::tab_stop(
            SharedString::from(format!("{command}-chip")),
            Some(corner),
            chip,
        )
    };
    div()
        .flex()
        .flex_none()
        .flex_wrap()
        .justify_end()
        .items_center()
        .gap_1()
        .max_w(HOTKEY_KEYS_MAX_WIDTH)
        .children(keys.iter().map(|key| {
            let removed = key.clone();
            chip(format!("{command}-{key}").into())
                .border_color(theme.border)
                .bg(theme.background)
                // As little room after the remove button as around it.
                .pr_0p5()
                .child(hotkeys::display(key))
                .child(
                    Button::icon(
                        SharedString::from(format!("hotkey-remove-{command}-{key}")),
                        "close",
                    )
                    .small()
                    .icon_color(theme.text_muted)
                    .on_click(move |_, _, cx| {
                        hotkeys::unrecord(command, &removed, cx);
                    }),
                )
        }))
        .child(stop(if recording {
            chip(format!("{command}-recording").into())
                .debug_selector(move || format!("hotkey-recording-{command}"))
                .border_color(theme.accent)
                .text_color(theme.accent)
                .cursor_pointer()
                .child("Press keys… (⎋ cancels)")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.recording.command = None;
                    cx.notify();
                }))
        } else {
            chip(format!("{command}-add").into())
                .debug_selector(move || format!("hotkey-add-{command}"))
                .border_color(theme.border)
                .cursor_pointer()
                .hover(|style| style.bg(theme.surface_hover))
                .child(Icon::new("plus").small().color(theme.text_muted))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.recording.command = Some(command);
                    this.recording.note = None;
                    cx.notify();
                }))
        }))
        .into_any_element()
}

#[cfg(test)]
#[path = "tests/shortcuts_view.rs"]
mod tests;
