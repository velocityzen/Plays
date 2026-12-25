//! The form that takes addresses (`AddressForm`) in a modal sheet over a
//! window: over a player window, to open what they name, and over a
//! playlist window, to add it to the playlist. A click outside it cancels,
//! as Escape does. It fades in as it opens, and out once it's done with,
//! as the app's menus do (`Fades`).

use gpui::prelude::*;
use gpui::{
    App, Context, Entity, EventEmitter, MouseButton, Pixels, Subscription, Window, black, div,
};

use super::form_view::{AddressEvent, AddressForm};
use ui::components::{Icon, Panel};
use ui::fade::{Fade, Fades};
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

/// Up till it's answered or cancelled, which it says once; then it fades
/// out, taking nothing, till its window lets go of it (`gone`).
pub struct AddressSheet {
    purpose: Purpose,
    pub(super) form: Entity<AddressForm>,
    /// Whether it's up, and how far in it is.
    shown: Fade,
    _form_events: Subscription,
}

impl EventEmitter<AddressEvent> for AddressSheet {}

impl AddressSheet {
    /// A sheet whose field holds `text`, if any, and says why it won't do,
    /// if so.
    pub fn new(
        purpose: Purpose,
        text: Option<&str>,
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
        let mut shown = Fade::default();
        shown.show(true, ui::now(cx), Fades::get(cx));
        Self {
            purpose,
            form,
            shown,
            _form_events: form_events,
        }
    }

    /// Whether it's up: neither answered nor cancelled yet.
    pub fn is_up(&self) -> bool {
        self.shown.shown()
    }

    /// Whether it's done with and all the way out, with nothing to draw.
    pub fn gone(&self, cx: &App) -> bool {
        !self.is_up() && !self.shown.fading(ui::now(cx))
    }

    /// Answered or cancelled, as `event` says: say so, and fade out. Only
    /// the first counts, as a second click can come before it's drawn again.
    fn done(&mut self, event: AddressEvent, cx: &mut Context<Self>) {
        if !self.is_up() {
            return;
        }
        self.shown.show(false, ui::now(cx), Fades::get(cx));
        cx.emit(event);
        cx.notify();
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
        let now = ui::now(cx);
        let up = self.is_up();
        if self.shown.fading(now) {
            window.request_animation_frame();
        }

        // It takes the mouse, so clicks inside it don't dismiss it.
        let card = Panel::new()
            .occlude()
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
            .child(self.form.clone())
            // On its way out, it's covered, so it takes nothing.
            .when(!up, |this| {
                this.child(div().absolute().top_0().left_0().size_full().occlude())
            });

        div()
            .id("addresses")
            .debug_selector(|| "addresses-sheet".into())
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .justify_center()
            // Otherwise the card stretches to the bottom of the window.
            .items_start()
            .pt(top)
            .px(MARGIN)
            .bg(black().opacity(dialog::BACKDROP))
            .opacity(self.shown.at(now))
            // On its way out, clicks around it reach what's under it.
            .when(up, |this| {
                this.occlude().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.done(AddressEvent::Dismiss, cx)),
                )
            })
            .child(card)
    }
}

#[cfg(test)]
#[path = "tests/sheet_view.rs"]
mod tests;
