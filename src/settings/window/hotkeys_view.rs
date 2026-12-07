//! Hotkeys: every command that takes keys, a group for each namespace,
//! narrowed to those what's typed in the search finds. Click + and press
//! keys to add one.

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, Div, Entity, Focusable as _, KeyDownEvent, SharedString, Stateful,
    Subscription, Window, div,
};

use super::form::{group, reset, row};
use super::{Pane, SettingsView};
use crate::api::Spec;
use crate::api::commands::NAMESPACES;
use crate::hotkeys;
use crate::palette::search::{self, Haystack};
use crate::settings::Settings;
use crate::settings::fields::setting;
use crate::ui::components::{Button, ComponentSize, ControlFrame, Icon, Sizable};
use crate::ui::focus;
use crate::ui::text_input::{Edited, TextInput};
use crate::ui::theme::settings::{HOTKEY_KEYS_MAX_WIDTH, HOTKEYS_COLOR};
use crate::ui::theme::{Theme, radius};

pub(super) struct HotkeysPane;

/// What's typed to find commands by, over the list.
pub(super) struct Search {
    input: Entity<TextInput>,
    /// Lists what it finds as it changes.
    _edited: Subscription,
}

impl Search {
    pub(super) fn new(cx: &mut Context<SettingsView>) -> Self {
        let input = cx.new(|cx| TextInput::new("Search commands and keys", cx));
        let edited = cx.subscribe(&input, |_, _, _: &Edited, cx| cx.notify());
        Self {
            input,
            _edited: edited,
        }
    }

    fn clear(&self, cx: &mut Context<SettingsView>) {
        self.input.update(cx, |input, cx| input.set_text("", cx));
    }
}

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

impl Pane for HotkeysPane {
    fn name(&self) -> &'static str {
        "Hotkeys"
    }

    fn icon(&self) -> &'static str {
        "keyboard"
    }

    fn color(&self) -> u32 {
        HOTKEYS_COLOR
    }

    /// The groups of commands the search finds, or, with nothing typed,
    /// all of them after the defaults' row.
    fn content(
        &self,
        view: &mut SettingsView,
        s: &Settings,
        theme: &Theme,
        _: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Vec<AnyElement> {
        let query = view.hotkeys_search.input.read(cx).text().to_owned();
        let mut groups = Vec::new();
        if query.trim().is_empty() {
            groups.push(group(
                None,
                vec![row(
                    "Default shortcuts",
                    Some(
                        "Shortcuts go to the block last clicked. Click + and press keys to add \
                         one."
                            .into(),
                    ),
                    Button::new("restore-hotkeys", "Restore")
                        .on_click(|_, _, cx| reset(&setting::HOTKEYS, cx)),
                )],
            ));
        }
        for (namespace, title) in NAMESPACES {
            let rows: Vec<AnyElement> = hotkeys::commands()
                .filter(|spec| spec.namespace() == namespace)
                .filter(|spec| finds(&query, spec, title, s.hotkeys.keys(spec.id)))
                .map(|spec| {
                    let note = view
                        .recording
                        .note
                        .as_ref()
                        .filter(|(noted, _)| *noted == spec.id)
                        .map(|(_, note)| note.clone());
                    row(
                        spec.title,
                        note,
                        key_chips(view, spec.id, s.hotkeys.keys(spec.id), theme, cx),
                    )
                })
                .collect();
            if !rows.is_empty() {
                groups.push(group(Some(title), rows));
            }
        }
        if groups.is_empty() {
            groups.push(
                div()
                    .debug_selector(|| "hotkeys-none".into())
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child("No commands found")
                    .into_any_element(),
            );
        }
        groups
    }

    /// The search, over the commands as they scroll.
    fn header(&self, view: &SettingsView, _: &Settings, _: &Theme) -> Option<AnyElement> {
        Some(view.hotkeys_search.input.clone().into_any_element())
    }

    /// Every command listed, and what's typed going to the search.
    fn enter(&self, view: &mut SettingsView, window: &mut Window, cx: &mut Context<SettingsView>) {
        view.hotkeys_search.clear(cx);
        window.focus(&view.hotkeys_search.input.focus_handle(cx));
    }

    /// While waiting for a shortcut, the keys pressed become it, those that
    /// work anywhere (⌘O and so on) too, which then stay out of the way
    /// (the key context has `Recording`), and Escape cancels. Otherwise
    /// Escape clears the search.
    fn key_down(
        &self,
        view: &mut SettingsView,
        event: &KeyDownEvent,
        cx: &mut Context<SettingsView>,
    ) {
        let pressed = &event.keystroke;
        let escape = pressed.key == "escape" && !pressed.modifiers.modified();
        let Some(command) = view.recording.command else {
            if escape && !view.hotkeys_search.input.read(cx).text().is_empty() {
                cx.stop_propagation();
                view.hotkeys_search.clear(cx);
            }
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

/// Whether each word of `query` is in `spec`'s title, its group or a
/// keyword, as the palette finds it, or in one of its keys as saved
/// (`cmd-o`) or shown (`⌘O`). Nothing typed finds every command.
fn finds(query: &str, spec: &Spec, group: &str, keys: &[String]) -> bool {
    let haystack = Haystack {
        title: spec.title,
        group,
        keywords: spec.keywords,
    };
    query.split_whitespace().all(|word| {
        let word = word.to_lowercase();
        search::rank(&word, &haystack).is_some()
            || keys.iter().any(|key| {
                key.to_lowercase().contains(&word)
                    || hotkeys::display(key).to_lowercase().contains(&word)
            })
    })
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
#[path = "tests/hotkeys_view.rs"]
mod tests;
