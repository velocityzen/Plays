//! The form with a text field for addresses, and its buttons.
//!
//! The field has one line at first, and Return confirms. It becomes a field of
//! several lines with its button, with ⇧Return, or when the user pastes
//! several addresses. Each address then has its own line, Return starts a new
//! line, and ⌘Return confirms (Ctrl+Enter on Linux).
//!
//! Below several lines, the form shows how many files and streams it opens, or
//! which address is not valid.

use gpui::prelude::*;
use gpui::{
    App, Context, Div, Entity, EventEmitter, Focusable, KeyBinding, SharedString, Subscription,
    Window, actions, div,
};

use super::addresses::{counted, sources, split, surely};
use media::Source;
use ui::components::{Button, Sizable};
use ui::text_input::{Edited, Paste, TextInput};
use ui::theme::Theme;
use ui::theme::addresses::{EXPAND_INSET, EXPAND_ROOM, ROWS};

actions!(addresses, [Confirm, Cancel, BreakLine]);

const CONTEXT: &str = "Addresses";

/// What opens from a field of several lines, as Return breaks one there,
/// and how it's shown.
const CONFIRM_KEY: &str = "secondary-enter";
const CONFIRM_SHOWN: &str = if cfg!(target_os = "macos") {
    "⌘↩"
} else {
    "Ctrl+Enter"
};

/// What it says under several lines with nothing on them.
const EMPTY: &str = "One address a line, or separated by commas";

/// Registers the keys of the form.
///
/// Return and ⌘Return confirm. In a field of several lines, Return starts a
/// new line, and only ⌘Return confirms. ⇧Return always starts a new line, and
/// Escape cancels.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", Confirm, Some(CONTEXT)),
        KeyBinding::new(CONFIRM_KEY, Confirm, Some(CONTEXT)),
        KeyBinding::new("shift-enter", BreakLine, Some(CONTEXT)),
        KeyBinding::new("escape", Cancel, Some(CONTEXT)),
    ]);
}

/// The result of the form.
#[derive(Clone, Debug)]
pub enum AddressEvent {
    /// The user confirmed. The files and streams are in the order of their
    /// addresses.
    Confirm(Vec<Source>),
    Dismiss,
}

/// A text field for addresses, with a button to confirm and one to cancel.
pub struct AddressForm {
    pub(super) input: Entity<TextInput>,
    /// What the button that takes what's typed says.
    confirm: SharedString,
    /// Its field has several lines.
    expanded: bool,
    /// The text it was last asked to open and couldn't: while the field
    /// holds it, why it won't do shows as an error.
    refused: Option<String>,
    _input_changed: Subscription,
}

impl EventEmitter<AddressEvent> for AddressForm {}

impl AddressForm {
    /// Creates an empty form. `confirm` is the title of the button that
    /// confirms.
    pub fn new(confirm: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            TextInput::new("https://example.com/live/stream.m3u8", cx)
                .large()
                .end_room(EXPAND_ROOM)
        });
        let input_changed = cx.subscribe(&input, |_, _, _: &Edited, cx| cx.notify());
        Self {
            input,
            confirm: confirm.into(),
            expanded: false,
            refused: None,
            _input_changed: input_changed,
        }
    }

    /// Focuses the text field.
    ///
    /// If the field is empty and the clipboard holds only addresses, it fills
    /// the field with them. The user can then confirm at once.
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.read(cx).text().is_empty()
            && let Some(text) = clipboard(cx)
            && surely(&text).is_some()
        {
            self.fill(text.trim(), cx);
        }
        window.focus(&self.input.focus_handle(cx));
    }

    /// Replaces the text in the field, and selects all of it.
    ///
    /// If `text` holds several addresses, each gets its own line. If an
    /// address is not valid, the form shows the error at once.
    pub fn fill(&mut self, text: &str, cx: &mut Context<Self>) {
        let lines = a_line_each(text);
        if lines.is_some() {
            self.set_expanded(true, cx);
        }
        let text = lines.unwrap_or_else(|| text.to_owned());
        self.input.update(cx, |input, cx| input.set_text(text, cx));
        let text = self.input.read(cx).text();
        self.refused = sources(text).is_err().then(|| text.to_owned());
    }

    fn set_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        self.expanded = expanded;
        let rows = if expanded { ROWS } else { 1 };
        self.input.update(cx, |input, cx| input.set_rows(rows, cx));
        cx.notify();
    }

    /// Give the field several lines, and each of several addresses in it
    /// its own. Whether it held several.
    fn expand(&mut self, cx: &mut Context<Self>) -> bool {
        self.set_expanded(true, cx);
        let lines = a_line_each(self.input.read(cx).text());
        if let Some(lines) = &lines {
            self.input.update(cx, |input, cx| input.rewrite(lines, cx));
        }
        lines.is_some()
    }

    /// The field's button: several lines, or one again.
    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.expanded {
            self.set_expanded(false, cx);
        } else {
            self.expand(cx);
        }
        window.focus(&self.input.focus_handle(cx));
    }

    /// ⇧Return: on to a line of its own, in a field of one line too.
    fn break_line(&mut self, _: &BreakLine, _: &mut Window, cx: &mut Context<Self>) {
        let on_its_own = !self.expanded && self.expand(cx);
        if !on_its_own && !self.input.read(cx).text().is_empty() {
            self.input.update(cx, |input, cx| input.insert("\n", cx));
        }
    }

    /// Several addresses pasted go in a line each, whatever stood between
    /// them, the cursor on a line of its own after them. One, the field
    /// pastes itself.
    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        let Some(lines) = clipboard(cx).and_then(|text| a_line_each(&text)) else {
            return;
        };
        cx.stop_propagation();
        self.set_expanded(true, cx);
        self.input.update(cx, |input, cx| {
            if input.line_before().trim().is_empty() {
                input.insert(&lines, cx);
            } else {
                input.insert(&format!("\n{lines}"), cx);
            }
        });
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).text();
        match sources(text) {
            Ok(sources) => cx.emit(AddressEvent::Confirm(sources)),
            Err(_) => {
                self.refused = Some(text.to_owned());
                cx.notify();
            }
        }
    }

    fn confirm(&mut self, _: &Confirm, _: &mut Window, cx: &mut Context<Self>) {
        self.submit(cx);
    }

    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(AddressEvent::Dismiss);
    }

    /// What it says under the field, if anything: how many streams and
    /// files it opens, where there may be several, or why it opens none.
    pub(super) fn note(&self, cx: &App) -> Option<Note> {
        let text = self.input.read(cx).text();
        match sources(text) {
            Err(why) if self.refused.as_deref() == Some(text) => Some(Note::Refused(why)),
            _ if self.expanded && text.trim().is_empty() => Some(Note::Says(EMPTY.into())),
            Err(why) => self.expanded.then_some(Note::Says(why)),
            Ok(sources) => {
                (self.expanded || sources.len() > 1).then(|| Note::Says(counted(&sources)))
            }
        }
    }

    /// The field, with the button that expands it over its end. One that
    /// holds several addresses stays expanded.
    fn field(&self, cx: &mut Context<Self>) -> Div {
        let (icon, does) = if self.expanded {
            ("minimize", "One line")
        } else {
            ("maximize", "Several lines")
        };
        let several = split(self.input.read(cx).text()).len() > 1;
        div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .child(self.input.clone())
            .child(
                div()
                    .absolute()
                    .top(EXPAND_INSET)
                    .right(EXPAND_INSET)
                    // A press on it isn't one on the field under it.
                    .occlude()
                    .child(
                        Button::icon("addresses-expand", icon)
                            .small()
                            .tooltip(does)
                            .disabled(self.expanded && several)
                            .on_click(cx.listener(|this, _, window, cx| this.toggle(window, cx))),
                    ),
            )
    }

    fn buttons(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_none()
            .justify_end()
            .gap_2()
            .child(
                Button::new("addresses-cancel", "Cancel")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(AddressEvent::Dismiss))),
            )
            .child(
                Button::new("addresses-confirm", self.confirm.clone())
                    .primary()
                    .when(self.expanded, |this| this.shortcut(CONFIRM_SHOWN))
                    .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
            )
    }
}

/// What a form says under its field.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Note {
    /// What it opens, or what isn't an address yet as it's typed.
    Says(String),
    /// Why it didn't open what it was asked to.
    Refused(String),
}

/// The addresses in `text`, a line each and an empty line after them, if
/// there are several: with the cursor there, each line shows from its
/// start, and what's typed or pasted next is on a line of its own.
fn a_line_each(text: &str) -> Option<String> {
    let addresses = split(text);
    (addresses.len() > 1).then(|| addresses.join("\n") + "\n")
}

fn clipboard(cx: &App) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

impl Render for AddressForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let note = self.note(cx).map(|note| {
            let (selector, color, text) = match note {
                Note::Says(text) => ("addresses-note", theme.text_muted, text),
                Note::Refused(why) => ("addresses-error", theme.danger, why),
            };
            div()
                .debug_selector(|| selector.into())
                .flex_none()
                .text_xs()
                .text_color(color)
                .child(text)
        });
        // In less room than it takes, only the field gets shorter.
        div()
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::break_line))
            .capture_action(cx.listener(Self::paste))
            .w_full()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .text_left()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .gap_1p5()
                    .child(self.field(cx))
                    .children(note),
            )
            .child(self.buttons(cx))
    }
}

#[cfg(test)]
#[path = "tests/form_view.rs"]
mod tests;
