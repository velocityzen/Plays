use std::panic::Location;

use gpui::prelude::*;
use gpui::{AnyElement, App, ElementId, Refineable, SharedString, StyleRefinement, Window, div};

use super::{ComponentSize, Sizable};
use crate::theme::{Look, Theme, backdrop, overlay, panel, radius, sheet};

/// A floating panel to put anything in. By default it is a menu's: the
/// theme's surface color with a hairline border, rounded corners and a
/// shadow, and no padding, as a menu's rows keep their own room.
/// [`overlay`](Self::overlay) makes it a panel on the picture instead,
/// padded, and [`note`](Self::note) is such a panel;
/// [`sheet`](Self::sheet) is a sheet's card. Its size sets its corners, its
/// text and, over the picture, its padding. Size, lay out and fill it like
/// a `div`; styles set on it win over its own.
/// [`scrollable`](Self::scrollable) makes what's in it scroll where it's
/// taller than the panel.
#[derive(IntoElement)]
pub struct Panel {
    /// What keeps its scrolling, if it scrolls: where it's drawn from,
    /// unless named.
    id: ElementId,
    /// What it's called, if named.
    name: Option<SharedString>,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    occlude: bool,
    overlay: bool,
    scrollable: bool,
    size: ComponentSize,
}

impl Default for Panel {
    #[track_caller]
    fn default() -> Self {
        Self::new()
    }
}

impl Panel {
    #[track_caller]
    pub fn new() -> Self {
        Self {
            id: ElementId::CodeLocation(*Location::caller()),
            name: None,
            style: StyleRefinement::default(),
            children: Vec::new(),
            occlude: false,
            overlay: false,
            scrollable: false,
            size: ComponentSize::default(),
        }
    }

    /// A note over the picture: a line on a pill.
    #[track_caller]
    pub fn note(text: impl IntoElement) -> Self {
        Self::new()
            .overlay()
            .rounded_full()
            .py(panel::NOTE_PADDING_Y)
            .child(text)
    }

    /// The card of a sheet ([`Sheet`](super::Sheet)): a menu's look with a
    /// sheet's corners and width, narrower where there's less room, and
    /// padded, what's in it one under the other.
    #[track_caller]
    pub fn sheet() -> Self {
        Self::new()
            .superellipse(radius::SHEET)
            .w(sheet::WIDTH)
            .max_w_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
    }

    /// For drawing over video, which is dark in both themes: light text
    /// and well-rounded superellipse corners, no border or shadow, over the
    /// picture as Settings' panel look shows it (see-through black when
    /// plain). Use `overlay::text_muted()` for dimmer text in it.
    pub fn overlay(mut self) -> Self {
        self.overlay = true;
        self
    }

    /// What's in it scrolls up and down where it's taller than the panel,
    /// as where its height is limited (`max_h`), shown only inside its
    /// padding, the panel itself staying whole.
    pub fn scrollable(mut self) -> Self {
        self.scrollable = true;
        self
    }

    /// What it's called: what tests find it by, and, if it scrolls, what
    /// keeps it scrolling on its own where panels are drawn from the same
    /// place side by side, which would otherwise scroll as one.
    pub fn id(mut self, name: impl Into<SharedString>) -> Self {
        let name = name.into();
        self.id = name.clone().into();
        self.name = Some(name);
        self
    }

    /// Take the mouse, so clicks and hovers don't reach what is under it:
    /// for menus and sheets, but not for notes, which would stop the block
    /// under them counting as hovered.
    pub fn occlude(mut self) -> Self {
        self.occlude = true;
        self
    }
}

impl Sizable for Panel {
    fn with_size(mut self, size: ComponentSize) -> Self {
        self.size = size;
        self
    }
}

impl Styled for Panel {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Panel {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Panel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let size = self.size;
        let panel = size.text(div().overflow_hidden());
        let mut panel = if self.overlay {
            let panel = panel
                .superellipse(size.pick(radius::OVERLAY))
                .p(size.pick(panel::OVERLAY_PADDING))
                .text_color(overlay::text());

            match backdrop::for_look(Look::get(cx).panels) {
                Some(backdrop) => panel.backdrop(backdrop),
                None => panel.bg(overlay::scrim()),
            }
        } else {
            let theme = Theme::get(window, cx);
            panel
                .superellipse(size.pick(radius::MENU))
                .border_1()
                .border_color(theme.border)
                .bg(theme.surface)
                .shadow_lg()
                .text_color(theme.text)
        };
        refine(panel.style(), self.style);
        let panel = panel
            .when(self.occlude, |this| this.occlude())
            .when_some(self.name, |this, name| {
                this.debug_selector(move || name.to_string())
            })
            .children(self.children);
        if self.scrollable {
            panel
                .id(self.id)
                .overflow_y_scroll()
                .overflow_clip_content_box()
                // What's under it doesn't scroll too.
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                .into_any_element()
        } else {
            panel.into_any_element()
        }
    }
}

/// Put `given`, a panel's style from outside, over `own`, its look's. Text
/// sized from outside (`text_xs`) keeps the look's color: gpui takes a
/// text style given whole, so it would be drawn in the color around it,
/// dark over the picture in light mode.
fn refine(own: &mut StyleRefinement, mut given: StyleRefinement) {
    let text = given.text.take();
    own.refine(&given);
    if let Some(text) = text {
        own.text.get_or_insert_with(Default::default).refine(&text);
    }
}

/// What a panel too short for what's in it scrolls, and how each look
/// draws the picture under an overlay panel.
#[cfg(test)]
#[path = "tests/panel.rs"]
mod tests;
