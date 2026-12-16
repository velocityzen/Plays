//! Adding streams to a block's playlist by their URLs: a modal sheet over
//! its playlist window with a field of several lines. What's typed or
//! pasted there is split at spaces and line breaks, each a URL (`urls`).
//! Add or ⌘Return adds them all, or says which one won't do and stays up;
//! Escape, Cancel or a click outside leaves the playlist as it was.

use gpui::prelude::*;
use gpui::{
    App, Context, Entity, EventEmitter, Focusable, KeyBinding, MouseButton, SharedString,
    Subscription, Window, actions, black, div,
};

use crate::hotkeys;
use crate::media::Source;
use crate::ui::components::{Button, Icon, Panel};
use crate::ui::text_input::{Edited, TextInput};
use crate::ui::theme::playlist::{URLS_ROWS, URLS_TOP};
use crate::ui::theme::text::TextStyle;
use crate::ui::theme::{Theme, dialog, radius};

actions!(add_urls, [Confirm, Cancel]);

const CONTEXT: &str = "AddUrls";

/// What adds, as Return breaks a line in its field.
const ADD_KEY: &str = "secondary-enter";

/// Its keys: ⌘Return adds; Escape cancels.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(ADD_KEY, Confirm, Some(CONTEXT)),
        KeyBinding::new("escape", Cancel, Some(CONTEXT)),
    ]);
}

#[derive(Clone, Debug)]
pub enum AddUrlsEvent {
    Add(Vec<Source>),
    Dismiss,
}

/// The most of a word that won't do that its error shows.
const SHOWN_OF_WORD: usize = 40;

/// The streams in `text`, split at spaces and line breaks, in order; or
/// why the first word that isn't a stream's URL won't do, or that there's
/// none.
pub fn urls(text: &str) -> Result<Vec<Source>, String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() {
        return Err("Enter the URL of a stream".into());
    }
    (words.into_iter())
        .map(|word| Source::parse_url(word).map_err(|why| format!("{}: {why}", shortened(word))))
        .collect()
}

/// `word` as an error shows it: up to `SHOWN_OF_WORD` characters, then
/// "…".
fn shortened(word: &str) -> String {
    match word.char_indices().nth(SHOWN_OF_WORD) {
        Some((at, _)) => format!("{}…", &word[..at]),
        None => word.to_owned(),
    }
}

pub struct AddUrlsSheet {
    input: Entity<TextInput>,
    error: Option<SharedString>,
    _input_changed: Subscription,
}

impl EventEmitter<AddUrlsEvent> for AddUrlsSheet {}

impl AddUrlsSheet {
    /// A sheet whose field holds `text`, if any, and says why it won't
    /// do, as Add would.
    pub fn new(text: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            let mut input =
                TextInput::new("https://example.com/live/stream.m3u8", cx).multi_line(URLS_ROWS);
            if let Some(text) = text {
                input.set_text(text.to_owned(), cx);
            }
            input
        });
        window.focus(&input.focus_handle(cx));
        let input_changed = cx.subscribe(&input, |this, _, _: &Edited, cx| {
            if this.error.take().is_some() {
                cx.notify();
            }
        });
        let error = text
            .and_then(|text| urls(text).err())
            .map(SharedString::from);
        Self {
            input,
            error,
            _input_changed: input_changed,
        }
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.input.focus_handle(cx));
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        match urls(self.input.read(cx).text()) {
            Ok(sources) => cx.emit(AddUrlsEvent::Add(sources)),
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
        cx.emit(AddUrlsEvent::Dismiss);
    }
}

impl Render for AddUrlsSheet {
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
                    .child(div().text_title().child("Add URLs")),
            )
            .child(div().text_xs().text_color(theme.text_muted).child(
                "Streams to add after the files picked, or after them all, one a line or \
                     separated by spaces.",
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(self.input.clone())
                    .when_some(self.error.clone(), |this, error| {
                        this.child(
                            div()
                                .debug_selector(|| "add-urls-error".into())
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
                        Button::new("add-urls-cancel", "Cancel")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(AddUrlsEvent::Dismiss))),
                    )
                    .child(
                        Button::new("add-urls-add", "Add")
                            .primary()
                            .shortcut(hotkeys::display(ADD_KEY))
                            .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                    ),
            );

        div()
            .id("add-urls")
            .debug_selector(|| "add-urls-sheet".into())
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .justify_center()
            // Otherwise the card stretches to the bottom of the window.
            .items_start()
            .pt(URLS_TOP)
            .px_3()
            .bg(black().opacity(dialog::BACKDROP))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(AddUrlsEvent::Dismiss)),
            )
            .child(card)
    }
}

#[cfg(test)]
#[path = "tests/add_urls_view.rs"]
mod tests;
