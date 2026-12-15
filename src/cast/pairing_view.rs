//! The PIN sheet: a modal sheet over the window whose block was cast to
//! a TV or speaker that asks for the PIN it shows, or its password, or in
//! front as it's played through. It shows how pairing goes (`pairing`),
//! looking at its thread as it goes, and takes the PIN typed, or the
//! password, hidden as it's typed.

use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    App, Context, Entity, EventEmitter, Focusable, KeyBinding, MouseButton, Task, Window, actions,
    black, div,
};

use super::Casting;
use super::pairing::{Pairer, StartPairing, Step};
use super::target::Asks;
use crate::ui::components::{Button, Icon, Panel, Sizable};
use crate::ui::text_input::TextInput;
use crate::ui::theme::text::TextStyle;
use crate::ui::theme::{Theme, dialog, radius};

/// How often the sheet looks at how pairing goes.
const PAIRING_POLL: Duration = Duration::from_millis(100);

actions!(pairing, [Confirm, Cancel]);

const CONTEXT: &str = "Pairing";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", Confirm, Some(CONTEXT)),
        KeyBinding::new("escape", Cancel, Some(CONTEXT)),
    ]);
}

#[derive(Clone, Debug)]
pub enum PairingEvent {
    /// Paired: what wanted it goes on.
    Paired,
    Dismiss,
}

pub struct PairingDialog {
    /// What it pairs with is called.
    name: String,
    /// What it asks for.
    asks: Asks,
    input: Entity<TextInput>,
    /// How pairing goes, as last shown.
    step: Step,
    /// The pairing, which stops once the sheet lets go of it.
    pairer: Pairer,
    /// The field has been focused for the PIN it shows.
    focused: bool,
    _follow: Task<()>,
}

impl EventEmitter<PairingEvent> for PairingDialog {}

impl PairingDialog {
    /// Pair with what's called `name`, which `asks` for a PIN or its
    /// password, starting with `start`.
    pub fn new(name: String, asks: Asks, start: StartPairing, cx: &mut Context<Self>) -> Self {
        let pairer = Pairer::start(&name, start, Casting::spawner(cx));
        let follow = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PAIRING_POLL).await;
                let going = this.update(cx, |this, cx| this.follow(cx));
                if !matches!(going, Ok(true)) {
                    break;
                }
            }
        });
        let input = cx.new(|cx| match asks {
            Asks::Pin => TextInput::new("PIN", cx).large(),
            Asks::Password => TextInput::new("Password", cx).large().masked(),
        });
        Self {
            name,
            asks,
            input,
            step: Step::Asking,
            pairer,
            focused: false,
            _follow: follow,
        }
    }

    /// What it says now.
    #[cfg(test)]
    pub fn says(&self) -> String {
        self.step.says(&self.name, self.asks).0
    }

    /// Its field, for tests to type into and look at.
    #[cfg(test)]
    pub fn input(&self) -> &Entity<TextInput> {
        &self.input
    }

    /// The TV shows a PIN, and the sheet waits for it to be typed.
    #[cfg(test)]
    pub fn wants_pin(&self) -> bool {
        matches!(self.step, Step::Showing { .. })
    }

    /// Show how pairing goes, and say so once it's paired. Whether it goes
    /// on.
    fn follow(&mut self, cx: &mut Context<Self>) -> bool {
        let step = self.pairer.step();
        if step != self.step {
            if matches!(step, Step::Showing { .. }) {
                // A PIN for the new one it shows.
                self.input.update(cx, |input, cx| input.set_text("", cx));
                self.focused = false;
            }
            self.step = step;
            cx.notify();
        }
        if self.step == Step::Paired {
            cx.emit(PairingEvent::Paired);
        }
        !self.step.is_over()
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.step, Step::Showing { .. }) {
            return;
        }
        let pin = self.input.read(cx).text().trim().to_owned();
        if pin.is_empty() {
            return;
        }
        self.pairer.check(pin);
        self.step = Step::Checking;
        cx.notify();
    }

    fn confirm(&mut self, _: &Confirm, _: &mut Window, cx: &mut Context<Self>) {
        self.submit(cx);
    }

    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(PairingEvent::Dismiss);
    }
}

impl Render for PairingDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let showing = matches!(self.step, Step::Showing { .. });
        if showing && !self.focused {
            self.focused = true;
            window.focus(&self.input.focus_handle(cx));
        }
        let (says, failure) = self.step.says(&self.name, self.asks);
        let failed = matches!(self.step, Step::Failed(_));
        let field = matches!(self.step, Step::Showing { .. } | Step::Checking);

        let buttons = div()
            .flex()
            .justify_end()
            .gap_2()
            .child(
                Button::new("pairing-cancel", if failed { "Close" } else { "Cancel" })
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PairingEvent::Dismiss))),
            )
            .when(!failed, |this| {
                this.child(
                    Button::new("pairing-pair", "Pair")
                        .primary()
                        .disabled(!showing)
                        .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                )
            });

        // It takes the mouse, so clicks inside it don't dismiss it.
        let body = div()
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(Icon::new("cast").color(theme.accent))
                    .child(div().text_title().child(format!("Pair with {}", self.name))),
            )
            .child(
                div()
                    .debug_selector(|| "pairing-says".into())
                    .text_sm()
                    .text_color(if failure {
                        theme.danger
                    } else {
                        theme.text_muted
                    })
                    .child(says),
            )
            .when(field, |this| this.child(self.input.clone()))
            .child(buttons);
        let card = Panel::new()
            .occlude()
            .superellipse(radius::DIALOG)
            .w(dialog::WIDTH)
            .max_w_full()
            .p_4()
            .child(body);

        div()
            .id("pairing")
            .debug_selector(|| "pairing".into())
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .justify_center()
            // Otherwise the card stretches to the bottom of the window.
            .items_start()
            .pt(dialog::TOP)
            .px_4()
            .bg(black().opacity(dialog::BACKDROP))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(PairingEvent::Dismiss)),
            )
            .child(card)
    }
}
