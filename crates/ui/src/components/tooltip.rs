use gpui::prelude::*;
use gpui::{AnyView, App, Context, SharedString, Window, div};

use super::{ComponentSize, Panel, Sizable};
use crate::theme::{Theme, panel};

/// What a control does, said while the mouse rests on it: a note centered
/// under the control (over it, with no room under it) with its name, and
/// its keys after it, dimmer, if it has any. gpui shows it after the mouse
/// has rested a second, keeps it inside the window, fades it in and out as
/// the app's `Fades` say, and takes it away (or keeps it from showing) on
/// a click or a scroll; give it to a
/// control with [`Button::tooltip`](super::Button::tooltip), or to
/// anything with an id with [`Tooltip::view`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tooltip {
    text: SharedString,
    keys: Option<SharedString>,
}

impl Tooltip {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            keys: None,
        }
    }

    /// The name it says, in place of the one it was made with.
    pub fn text(mut self, text: impl Into<SharedString>) -> Self {
        self.text = text.into();
        self
    }

    /// Shown after the name, dimmer, such as "⌘O".
    pub fn keys(mut self, keys: Option<impl Into<SharedString>>) -> Self {
        self.keys = keys.map(Into::into);
        self
    }

    /// What gpui's `tooltip` takes.
    pub fn view(&self, cx: &mut App) -> AnyView {
        let tooltip = self.clone();
        cx.new(|_| tooltip).into()
    }
}

impl<T: Into<SharedString>> From<T> for Tooltip {
    fn from(text: T) -> Self {
        Self::new(text)
    }
}

impl Render for Tooltip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = Theme::get(window, cx).text_muted;
        let keys = self
            .keys
            .clone()
            .map(|keys| div().text_color(muted).child(keys));
        Panel::note(
            div()
                .flex()
                .gap_2()
                .whitespace_nowrap()
                .child(self.text.clone())
                .children(keys),
        )
        .with_size(ComponentSize::Small)
        .px(panel::TOOLTIP_PADDING_X)
        .id("tooltip")
    }
}

#[cfg(test)]
#[path = "tests/tooltip.rs"]
mod tests;
