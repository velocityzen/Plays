//! Opening streams by their URLs: a form with one field, which an empty
//! window shows in its ring, and a modal sheet with the form for windows
//! already playing. Several URLs, a space apart, open at once, as several
//! files do.

use gpui::prelude::*;
use gpui::{
    App, Context, Entity, EventEmitter, Focusable, KeyBinding, MouseButton, SharedString,
    Subscription, Window, actions, black, div,
};

use crate::block::urls;
use media::Source;
use ui::components::{Button, Icon, Panel, Sizable};
use ui::text_input::{Edited, TextInput};
use ui::theme::text::TextStyle;
use ui::theme::{Theme, dialog, radius};

actions!(open_url, [Confirm, Cancel]);

const CONTEXT: &str = "OpenUrl";

/// The Open URL form's keys: Return opens, Escape cancels.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", Confirm, Some(CONTEXT)),
        KeyBinding::new("escape", Cancel, Some(CONTEXT)),
    ]);
}

#[derive(Clone, Debug)]
pub enum OpenUrlEvent {
    /// The streams typed, in order.
    Open(Vec<Source>),
    Dismiss,
}

/// The URL field with its Cancel and Open buttons. Return opens what's
/// typed, Escape cancels.
pub struct UrlForm {
    input: Entity<TextInput>,
    error: Option<SharedString>,
    centered: bool,
    _input_changed: Subscription,
}

impl EventEmitter<OpenUrlEvent> for UrlForm {}

impl UrlForm {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new("https://example.com/live/stream.m3u8", cx).large());
        let input_changed = cx.subscribe(&input, |this, _, _: &Edited, cx| {
            if this.error.take().is_some() {
                cx.notify();
            }
        });
        Self {
            input,
            error: None,
            centered: false,
            _input_changed: input_changed,
        }
    }

    /// The buttons go in the middle, rather than at the end like a dialog's.
    pub fn centered(mut self) -> Self {
        self.centered = true;
        self
    }

    /// Focus the field. An empty one takes the clipboard when it holds
    /// streams' URLs and nothing else, ready to confirm.
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.read(cx).text().is_empty()
            && let Some(text) = cx.read_from_clipboard().and_then(|item| item.text())
            && let Ok(sources) = urls(&text)
        {
            let addresses: Vec<String> = sources.iter().map(Source::address).collect();
            self.input
                .update(cx, |input, cx| input.set_text(addresses.join(" "), cx));
        }
        window.focus(&self.input.focus_handle(cx));
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.set_text("", cx));
        self.error = None;
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        match urls(self.input.read(cx).text()) {
            Ok(sources) => cx.emit(OpenUrlEvent::Open(sources)),
            Err(why) => {
                self.error = Some(why.into());
                cx.notify();
            }
        }
    }

    fn confirm(&mut self, _: &Confirm, _: &mut Window, cx: &mut Context<Self>) {
        self.submit(cx);
    }

    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(OpenUrlEvent::Dismiss);
    }
}

impl Render for UrlForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        div()
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .text_left()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(self.input.clone())
                    .when_some(self.error.clone(), |this, error| {
                        this.child(
                            div()
                                .debug_selector(|| "open-url-error".into())
                                .text_xs()
                                .text_color(theme.danger)
                                .child(error),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .map(|this| {
                        if self.centered {
                            this.justify_center()
                        } else {
                            this.justify_end()
                        }
                    })
                    .gap_2()
                    .child(
                        Button::new("open-url-cancel", "Cancel")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(OpenUrlEvent::Dismiss))),
                    )
                    .child(
                        Button::new("open-url-open", "Open")
                            .primary()
                            .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                    ),
            )
    }
}

/// The form in a modal sheet, for windows that are already playing.
pub struct OpenUrlDialog {
    form: Entity<UrlForm>,
    _form_events: Subscription,
}

impl EventEmitter<OpenUrlEvent> for OpenUrlDialog {}

impl OpenUrlDialog {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let form = cx.new(UrlForm::new);
        form.update(cx, |form, cx| form.focus(window, cx));
        let form_events = cx.subscribe(&form, |_, _, event: &OpenUrlEvent, cx| {
            cx.emit(event.clone());
        });
        Self {
            form,
            _form_events: form_events,
        }
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form.update(cx, |form, cx| form.focus(window, cx));
    }
}

impl Render for OpenUrlDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);

        // It takes the mouse, so clicks inside it don't dismiss it.
        let card = Panel::new()
            .occlude()
            .superellipse(radius::DIALOG)
            .w(dialog::WIDTH)
            .max_w_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(Icon::new("link").color(theme.accent))
                    .child(div().text_title().child("Open a stream")),
            )
            .child(div().text_xs().text_color(theme.text_muted).child(
                "Video or audio over HTTP(S), HLS and DASH playlists, RTMP or RTSP. \
                 Several open at once, separated by spaces.",
            ))
            .child(self.form.clone());

        div()
            .id("open-url")
            .debug_selector(|| "open-url-sheet".into())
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
                cx.listener(|_, _, _, cx| cx.emit(OpenUrlEvent::Dismiss)),
            )
            .child(card)
    }
}

#[cfg(test)]
#[path = "tests/open_url_view.rs"]
mod tests;
