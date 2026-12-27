use gpui::prelude::*;
use gpui::{AnyElement, App, Refineable, StyleRefinement, Window, div};

use super::{ComponentSize, Sizable};
use crate::theme::{Theme, radius};

/// A flat card with the surface color, a thin border and rounded corners.
///
/// Use it for a group of related rows. The size sets the radius of the
/// corners. Lay out and fill the card like a `div`. Styles that you set
/// replace the styles of the card.
#[derive(IntoElement, Default)]
pub struct Card {
    style: StyleRefinement,
    children: Vec<AnyElement>,
    size: ComponentSize,
}

impl Card {
    /// Creates an empty card of the medium size.
    pub fn new() -> Self {
        Self::default()
    }
}

impl Sizable for Card {
    fn with_size(mut self, size: ComponentSize) -> Self {
        self.size = size;
        self
    }
}

impl Styled for Card {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Card {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Card {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let mut card = div()
            .superellipse(self.size.pick(radius::CARD))
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface);
        card.style().refine(&self.style);
        card.children(self.children)
    }
}
