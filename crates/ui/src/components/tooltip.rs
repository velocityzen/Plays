use gpui::prelude::*;
use gpui::{AnyView, App, Context, SharedString, Window, div};

use super::{ComponentSize, Panel, Sizable};
use crate::theme::{Theme, panel};

/// A note that says what a control does, while the mouse rests on the control.
///
/// The tooltip has a text and an optional keyboard shortcut in a dimmer color.
/// It shows after one second, centered under the control, or above it if there
/// is no space below. It stays inside the window. A click or a scroll hides
/// it.
///
/// Use [`Button::tooltip`](super::Button::tooltip) for a button. For another
/// element with an id, pass [`Tooltip::view`] to the `tooltip` method of gpui.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tooltip {
    text: SharedString,
    keys: Option<SharedString>,
}

impl Tooltip {
    /// Creates a tooltip with a text and no shortcut.
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            keys: None,
        }
    }

    /// Replaces the text.
    pub fn text(mut self, text: impl Into<SharedString>) -> Self {
        self.text = text.into();
        self
    }

    /// Sets the keyboard shortcut to show after the text, such as "⌘O". `None`
    /// shows no shortcut.
    pub fn keys(mut self, keys: Option<impl Into<SharedString>>) -> Self {
        self.keys = keys.map(Into::into);
        self
    }

    /// Creates the view that the `tooltip` method of a gpui element needs.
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
