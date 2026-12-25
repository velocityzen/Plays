//! Naming something: a modal sheet over the window with one field, holding
//! the name it has, if any, to type over. Return names it, a blank name
//! taking the name away; Escape, Cancel or a click outside leaves it as it
//! was. What it names says whether the name will do, the sheet showing why
//! not and staying up, or closes it.

use gpui::prelude::*;
use gpui::{
    App, Context, Entity, EventEmitter, Focusable, KeyBinding, SharedString, Subscription, Window,
    actions, div,
};

use super::{Button, Panel, Sheet, Sizable};
use crate::text_input::{Edited, TextInput};
use crate::theme::text::TextStyle;
use crate::theme::{Theme, dialog, radius};

actions!(name_sheet, [Confirm, Cancel]);

const CONTEXT: &str = "NameSheet";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", Confirm, Some(CONTEXT)),
        KeyBinding::new("escape", Cancel, Some(CONTEXT)),
    ]);
}

#[derive(Clone, Debug)]
pub enum NameEvent {
    /// The name typed, as it is: blank for none.
    Name(String),
    Dismiss,
}

pub struct NameSheet {
    /// What tests find it by, and its error by, with `-error`.
    id: &'static str,
    title: SharedString,
    input: Entity<TextInput>,
    error: Option<SharedString>,
    sheet: Sheet,
    _input_changed: Subscription,
}

impl EventEmitter<NameEvent> for NameSheet {}

impl NameSheet {
    /// A sheet titled `title`, its field holding `name`, all selected, in
    /// the place of the one as far in as `before`, if any.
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
            input,
            error: None,
            sheet: Sheet::open(before, cx),
            _input_changed: input_changed,
        }
    }

    /// Whether it's up, and how far in it is.
    pub fn sheet(&self) -> Sheet {
        self.sheet
    }

    /// Done with, as the name typed will do or it's dismissed: fade out.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.sheet.close(cx);
        cx.notify();
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.input.focus_handle(cx));
    }

    /// Why the name typed won't do; typing takes it away.
    pub fn refuse(&mut self, why: impl Into<SharedString>, cx: &mut Context<Self>) {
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

        let card = Panel::new()
            .superellipse(radius::DIALOG)
            .w(dialog::WIDTH)
            .max_w_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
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
                        Button::new("name-confirm", "Rename")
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
            .pt(dialog::TOP)
            .px_4();
        let dismiss = cx.listener(|this, _, _, cx| this.dismiss(cx));
        self.sheet.draw(over, card, dismiss, window, cx)
    }
}

#[cfg(test)]
#[path = "tests/name_sheet.rs"]
mod tests;
