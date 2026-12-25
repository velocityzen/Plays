use std::panic::Location;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ElementId, Pixels, Refineable, SharedString, StyleRefinement, Window, div, px,
};

use super::{ComponentSize, Sizable};
use crate::theme::{Look, Theme, backdrop, panel, radius, sheet};

/// A floating panel to put anything in, which shows what's under it, a
/// picture or the window, as Settings' panel look says, in the theme's
/// colors, with a hairline border and a shadow. They all look so, and
/// differ in their corners and the room inside: well-rounded and padded,
/// as the controls over a video ([`new`](Self::new)); a line on a pill
/// ([`note`](Self::note)); a menu ([`menu`](Self::menu)); and a sheet's
/// card ([`sheet`](Self::sheet)). Its size sets its corners, its text and
/// its padding. Size, lay out and fill it like a `div`; styles set on it
/// win over its own.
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
    /// Its corners and padding, by size.
    corners: [Pixels; 3],
    padding: [Pixels; 3],
    occlude: bool,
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
            corners: radius::PANEL,
            padding: panel::PADDING,
            occlude: false,
            scrollable: false,
            size: ComponentSize::default(),
        }
    }

    /// A note: a line on a pill.
    #[track_caller]
    pub fn note(text: impl IntoElement) -> Self {
        Self::new()
            .rounded_full()
            .py(panel::NOTE_PADDING_Y)
            .child(text)
    }

    /// A menu, which takes the mouse, not padded: its rows keep their own
    /// room.
    #[track_caller]
    pub fn menu() -> Self {
        Self {
            corners: radius::MENU,
            padding: [px(0.); 3],
            ..Self::new().occlude()
        }
    }

    /// The card of a sheet ([`Sheet`](super::Sheet)), as wide as sheets
    /// are, narrower where there's less room, what's in it one under the
    /// other.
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

    /// Take the mouse, so clicks and hovers don't reach what is under it, as
    /// menus and sheets do: not for notes, which would stop the block under
    /// them counting as hovered.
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
        let theme = Theme::get(window, cx);
        let panel = size
            .text(div().overflow_hidden())
            .superellipse(size.pick(self.corners))
            .p(size.pick(self.padding))
            .border(panel::BORDER)
            .border_color(panel::line(theme.dark))
            .shadow_lg()
            .text_color(theme.text);
        let mut panel = match backdrop::for_look(Look::get(cx).panels, theme.dark) {
            Some(backdrop) => panel.backdrop(backdrop),
            None => panel.bg(backdrop::plain(theme.dark)),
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
/// draws what's under a panel.
#[cfg(test)]
#[path = "tests/panel.rs"]
mod tests;
