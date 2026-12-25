//! The form that takes addresses (`AddressForm`) in a modal sheet over a
//! window: over a player window, to open what they name, and over a
//! playlist window, to add it to the playlist. A click outside it cancels,
//! as Escape does.

use gpui::prelude::*;
use gpui::{Context, Entity, EventEmitter, Pixels, Subscription, Window, div};

use super::form_view::{AddressEvent, AddressForm};
use ui::components::{Icon, Panel, Sheet};
use ui::theme::addresses::{MARGIN, TOP, TOP_LEAST};
use ui::theme::text::TextStyle;
use ui::theme::{Theme, dialog, radius};

/// What a sheet's addresses are for.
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

/// Up till it's answered or cancelled, which it says once.
pub struct AddressSheet {
    purpose: Purpose,
    pub(super) form: Entity<AddressForm>,
    sheet: Sheet,
    _form_events: Subscription,
}

impl EventEmitter<AddressEvent> for AddressSheet {}

impl AddressSheet {
    /// A sheet whose field holds `text`, if any, and says why it won't do,
    /// if so, in the place of the one as far in as `before`, if any.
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

    /// Whether it's up, and how far in it is.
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

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form.update(cx, |form, cx| form.focus(window, cx));
    }
}

/// How far below the top of a window `height` high the sheet sits.
fn top(height: Pixels) -> Pixels {
    (height * TOP).clamp(TOP_LEAST, dialog::TOP)
}

impl Render for AddressSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let height = window.viewport_size().height;
        let top = top(height);

        let card = Panel::new()
            .superellipse(radius::DIALOG)
            .w(dialog::WIDTH)
            .max_w_full()
            .max_h(height - top - MARGIN)
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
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
