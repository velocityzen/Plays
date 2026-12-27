//! The sheet for a PIN or a password.
//!
//! It opens over a window when a device needs to be paired before Plays can
//! cast to it or play sound through it. The sheet shows the state of the
//! pairing, and takes the PIN or the password. A password is hidden while the
//! user types it.

use std::time::Duration;

use gpui::prelude::*;
use gpui::{App, Context, Entity, EventEmitter, Focusable, KeyBinding, Task, Window, actions, div};

use super::Casting;
use super::pairing::{Pairer, StartPairing, Step};
use super::target::Asks;
use ui::components::{Button, Icon, Panel, Sheet, Sizable};
use ui::text_input::TextInput;
use ui::theme::text::TextStyle;
use ui::theme::{Theme, sheet};

/// How often the sheet looks at how pairing goes.
const PAIRING_POLL: Duration = Duration::from_millis(100);

actions!(pairing, [Confirm, Cancel]);

const CONTEXT: &str = "Pairing";

/// Binds the keys of the sheet: Enter confirms, and Escape cancels.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", Confirm, Some(CONTEXT)),
        KeyBinding::new("escape", Cancel, Some(CONTEXT)),
    ]);
}

/// An event that the sheet emits when it closes.
#[derive(Clone, Debug)]
pub enum PairingEvent {
    /// The pairing succeeded, so the cast or the output can continue.
    Paired,
    Dismiss,
}

/// The sheet that pairs with one device.
pub struct PairingSheet {
    /// What it pairs with is called.
    name: String,
    /// What it asks for.
    asks: Asks,
    input: Entity<TextInput>,
    /// How pairing goes, as last shown.
    step: Step,
    /// The pairing, which stops once the sheet lets go of it, as it's done
    /// with.
    pairer: Option<Pairer>,
    /// The field has been focused for the PIN it shows.
    focused: bool,
    sheet: Sheet,
    _follow: Task<()>,
}

impl EventEmitter<PairingEvent> for PairingSheet {}

impl PairingSheet {
    /// Opens the sheet, and starts to pair with the device that has this name.
    ///
    /// `asks` says whether the device needs a PIN or a password, and `start`
    /// starts the pairing. `before` is the sheet that this one replaces, if
    /// any. The new sheet starts with the opacity of that one.
    pub fn new(
        name: String,
        asks: Asks,
        start: StartPairing,
        before: Option<Sheet>,
        cx: &mut Context<Self>,
    ) -> Self {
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
            pairer: Some(pairer),
            focused: false,
            sheet: Sheet::open(before, cx),
            _follow: follow,
        }
    }

    /// Returns the state of the sheet: whether it is open, and how far it has
    /// faded in.
    pub fn sheet(&self) -> Sheet {
        self.sheet
    }

    /// Paired or dismissed, as `event` says: say so, stop pairing, and fade
    /// out.
    fn done(&mut self, event: PairingEvent, cx: &mut Context<Self>) {
        if self.sheet.close(cx) {
            self.pairer = None;
            cx.emit(event);
            cx.notify();
        }
    }

    /// Returns the text that the sheet shows.
    #[cfg(test)]
    pub fn says(&self) -> String {
        self.step.message(&self.name, self.asks).0
    }

    /// Returns the text field of the sheet.
    #[cfg(test)]
    pub fn input(&self) -> &Entity<TextInput> {
        &self.input
    }

    /// Returns `true` if the sheet waits for the user to enter the PIN or the
    /// password.
    #[cfg(test)]
    pub fn wants_pin(&self) -> bool {
        matches!(self.step, Step::Showing { .. })
    }

    /// Show how pairing goes, and say so once it's paired. Whether it goes
    /// on.
    fn follow(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(pairer) = &self.pairer else {
            return false;
        };
        let step = pairer.step();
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
            self.done(PairingEvent::Paired, cx);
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
        let Some(pairer) = &self.pairer else {
            return;
        };
        pairer.check(pin);
        self.step = Step::Checking;
        cx.notify();
    }

    fn confirm(&mut self, _: &Confirm, _: &mut Window, cx: &mut Context<Self>) {
        self.submit(cx);
    }

    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        self.done(PairingEvent::Dismiss, cx);
    }
}

impl Render for PairingSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let showing = matches!(self.step, Step::Showing { .. });
        if showing && !self.focused && self.sheet.is_up() {
            self.focused = true;
            window.focus(&self.input.focus_handle(cx));
        }
        let (says, failure) = self.step.message(&self.name, self.asks);
        let failed = matches!(self.step, Step::Failed(_));
        let field = matches!(self.step, Step::Showing { .. } | Step::Checking);

        let buttons = div()
            .flex()
            .justify_end()
            .gap_2()
            .child(
                Button::new("pairing-cancel", if failed { "Close" } else { "Cancel" })
                    .on_click(cx.listener(|this, _, _, cx| this.done(PairingEvent::Dismiss, cx))),
            )
            .when(!failed, |this| {
                this.child(
                    Button::new("pairing-pair", "Pair")
                        .primary()
                        .disabled(!showing)
                        .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                )
            });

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
        let card = Panel::sheet().child(body);

        let over = div()
            .id("pairing")
            .debug_selector(|| "pairing".into())
            .pt(sheet::TOP)
            .px_4();
        let dismiss = cx.listener(|this, _, _, cx| this.done(PairingEvent::Dismiss, cx));
        self.sheet.draw(over, card, dismiss, window, cx)
    }
}

#[cfg(test)]
#[path = "tests/pairing_view.rs"]
mod tests;
