//! A modal sheet that asks for a name.
//!
//! The sheet covers the window and has one text field with the current name.
//! Return, or the Rename or Save button, confirms the name. Escape, the Cancel button or
//! a click outside the card cancels.
//!
//! The sheet reports the result as a [`NameEvent`] and stays open. The owner
//! then calls [`NameSheet::close`], or [`NameSheet::show_error`] if the name is
//! not valid.

use gpui::prelude::*;
use gpui::{
    App, Context, Entity, EventEmitter, Focusable, KeyBinding, SharedString, Subscription, Window,
    actions, div,
};

use super::{Button, Panel, Sheet, Sizable};
use crate::text_input::{Edited, TextInput};
use crate::theme::text::TextStyle;
use crate::theme::{Theme, sheet};

actions!(name_sheet, [Confirm, Cancel]);

const CONTEXT: &str = "NameSheet";

/// Binds Return and Escape for name sheets.
///
/// Call it once when the app starts. Also call
/// [`text_input::bind_keys`](crate::text_input::bind_keys), because the sheet
/// contains a text field.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", Confirm, Some(CONTEXT)),
        KeyBinding::new("escape", Cancel, Some(CONTEXT)),
    ]);
}

/// The answer of the user to a name sheet.
#[derive(Clone, Debug)]
pub enum NameEvent {
    /// The user confirmed this name.
    ///
    /// The text is exactly what the user typed. If it is blank, remove the
    /// name.
    Name(String),
    /// The user canceled.
    Dismiss,
}

/// The view of a modal sheet that asks for a name.
///
/// It emits a [`NameEvent`]. Draw it as a child of the root element of the
/// window, over the other content.
pub struct NameSheet {
    /// What tests find it by, and its error by, with `-error`.
    id: &'static str,
    title: SharedString,
    /// What the button that confirms the name says.
    action: &'static str,
    input: Entity<TextInput>,
    error: Option<SharedString>,
    sheet: Sheet,
    _input_changed: Subscription,
}

impl EventEmitter<NameEvent> for NameSheet {}

impl NameSheet {
    /// Creates a sheet, focuses its text field, and starts to fade it in.
    ///
    /// - `id` is the debug selector of the sheet for tests. The selector of
    ///   the error message is `{id}-error`.
    /// - `title` is the title on the card.
    /// - `name` is the current name, which is selected in the field. `None`
    ///   leaves the field empty.
    /// - `before` is the sheet that this sheet replaces, if any. The new sheet
    ///   continues from its opacity.
    pub fn new(
        id: &'static str,
        title: impl Into<SharedString>,
        name: Option<&str>,
        before: Option<Sheet>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            let mut input = TextInput::new("No name", cx).large();
            input.set_text(name.unwrap_or_default().to_owned(), cx);
            input
        });
        window.focus(&input.focus_handle(cx));
        let input_changed = cx.subscribe(&input, |this, _, _: &Edited, cx| {
            if this.error.take().is_some() {
                cx.notify();
            }
        });
        Self {
            id,
            title: title.into(),
            action: "Rename",
            input,
            error: None,
            sheet: Sheet::open(before, cx),
            _input_changed: input_changed,
        }
    }

    /// Makes the sheet ask for the name of something new.
    ///
    /// The button is then Save, not Rename, and the empty field does not say
    /// that there is no name.
    pub fn saves(mut self, cx: &mut Context<Self>) -> Self {
        self.action = "Save";
        (self.input).update(cx, |input, cx| input.set_placeholder("Name", cx));
        self
    }

    /// Returns the state of the sheet: whether it is open, and its fade.
    pub fn sheet(&self) -> Sheet {
        self.sheet
    }

    /// Closes the sheet, which then fades out.
    ///
    /// Keep the view until [`Sheet::is_gone`] returns `true`.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.sheet.close(cx);
        cx.notify();
    }

    /// Moves the keyboard focus to the text field.
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.input.focus_handle(cx));
    }

    /// Shows why the name is not valid. The message disappears when the user
    /// edits the name.
    pub fn show_error(&mut self, why: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.error = Some(why.into());
        cx.notify();
    }

    /// Say `event`, while it's up: a second click can come before it's
    /// drawn again, closed.
    fn say(&self, event: NameEvent, cx: &mut Context<Self>) {
        if self.sheet.is_up() {
            cx.emit(event);
        }
    }

    fn dismiss(&self, cx: &mut Context<Self>) {
        self.say(NameEvent::Dismiss, cx);
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        self.say(NameEvent::Name(self.input.read(cx).text().to_owned()), cx);
    }

    fn confirm(&mut self, _: &Confirm, _: &mut Window, cx: &mut Context<Self>) {
        self.submit(cx);
    }

    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        self.dismiss(cx);
    }
}

impl Render for NameSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let id = self.id;

        let card = Panel::sheet()
            .child(div().text_title().child(self.title.clone()))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(self.input.clone())
                    .when_some(self.error.clone(), |this, error| {
                        this.child(
                            div()
                                .debug_selector(move || format!("{id}-error"))
                                .text_xs()
                                .text_color(theme.danger)
                                .child(error),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("name-cancel", "Cancel")
                            .on_click(cx.listener(|this, _, _, cx| this.dismiss(cx))),
                    )
                    .child(
                        Button::new("name-confirm", self.action)
                            .primary()
                            .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                    ),
            );

        let over = div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .pt(sheet::TOP)
            .px_4();
        let dismiss = cx.listener(|this, _, _, cx| this.dismiss(cx));
        self.sheet.draw(over, card, dismiss, window, cx)
    }
}

#[cfg(test)]
#[path = "tests/name_sheet.rs"]
mod tests;
