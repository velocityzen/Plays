//! The sheet that shows the form for addresses over a window.
//!
//! A click outside the sheet cancels it, in the same way as Escape.

use gpui::prelude::*;
use gpui::{Context, Entity, EventEmitter, Pixels, Subscription, Window, div};

use super::form_view::{AddressEvent, AddressForm};
use ui::components::{Icon, Panel, Sheet};
use ui::theme::addresses::{MARGIN, MIN_TOP, TOP};
use ui::theme::text::TextStyle;
use ui::theme::{Theme, sheet};

/// What happens with the addresses of a sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Open,
    AddToPlaylist,
}

impl Purpose {
    fn title(self) -> &'static str {
        match self {
            Self::Open => "Open URLs",
            Self::AddToPlaylist => "Add URLs",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Self::Open => {
                "Video or audio over HTTP(S), HLS and DASH playlists, RTMP or RTSP, and files \
                 and folders by their paths. Several open at once."
            }
            Self::AddToPlaylist => {
                "Streams by their URLs, and files and folders by their paths. They go after the \
                 files picked, or after them all."
            }
        }
    }

    fn confirm(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::AddToPlaylist => "Add",
        }
    }
}

/// A sheet with a form for addresses.
///
/// It sends one [`AddressEvent`] when the user confirms or cancels, and then
/// fades out.
pub struct AddressSheet {
    purpose: Purpose,
    pub(super) form: Entity<AddressForm>,
    sheet: Sheet,
    _form_events: Subscription,
}

impl EventEmitter<AddressEvent> for AddressSheet {}

impl AddressSheet {
    /// Creates a sheet and focuses its field.
    ///
    /// `text` goes into the field, with an error if one of its addresses is
    /// not valid. `before` is the state of a sheet that this one replaces. The
    /// new sheet then continues its animation from there.
    pub fn new(
        purpose: Purpose,
        text: Option<&str>,
        before: Option<Sheet>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let form = cx.new(|cx| AddressForm::new(purpose.confirm(), cx));
        form.update(cx, |form, cx| {
            if let Some(text) = text {
                form.fill(text, cx);
            }
            form.focus(window, cx);
        });
        let form_events = cx.subscribe(&form, |this, _, event: &AddressEvent, cx| {
            this.done(event.clone(), cx);
        });
        Self {
            purpose,
            form,
            sheet: Sheet::open(before, cx),
            _form_events: form_events,
        }
    }

    /// Returns the state of the sheet: whether it is open, and how far its
    /// animation is.
    pub fn sheet(&self) -> Sheet {
        self.sheet
    }

    /// Answered or cancelled, as `event` says: say so, and fade out.
    fn done(&mut self, event: AddressEvent, cx: &mut Context<Self>) {
        if self.sheet.close(cx) {
            cx.emit(event);
            cx.notify();
        }
    }

    /// Focuses the text field of the form. See [`AddressForm::focus`].
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form.update(cx, |form, cx| form.focus(window, cx));
    }
}

/// How far below the top of a window `height` high the sheet sits.
fn top(height: Pixels) -> Pixels {
    (height * TOP).clamp(MIN_TOP, sheet::TOP)
}

impl Render for AddressSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let height = window.viewport_size().height;
        let top = top(height);

        let card = Panel::sheet()
            .max_h(height - top - MARGIN)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .child(Icon::new("link").color(theme.accent))
                    .child(div().text_title().child(self.purpose.title())),
            )
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(self.purpose.about()),
            )
            .child(self.form.clone());

        let over = div()
            .id("addresses")
            .debug_selector(|| "addresses-sheet".into())
            .pt(top)
            .px(MARGIN);
        let dismiss = cx.listener(|this, _, _, cx| this.done(AddressEvent::Dismiss, cx));
        self.sheet.draw(over, card, dismiss, window, cx)
    }
}

#[cfg(test)]
#[path = "tests/sheet_view.rs"]
mod tests;
