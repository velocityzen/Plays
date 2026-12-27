use std::panic::Location;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ElementId, Pixels, Refineable, SharedString, StyleRefinement, Window, div, px,
};

use super::{ComponentSize, Sizable};
use crate::theme::{Look, Theme, backdrop, panel, radius, sheet};

/// A floating panel over a picture or a window.
///
/// A panel shows what is under it, in the style of [`Look::panels`]. It has a
/// thin border and a shadow. There are four kinds, which differ in their
/// corners and their padding:
///
/// - [`new`](Self::new) creates a panel with large corners and padding, such
///   as the controls over a video.
/// - [`note`](Self::note) creates a pill with one line of text.
/// - [`menu`](Self::menu) creates a menu.
/// - [`sheet`](Self::sheet) creates the card of a modal sheet.
///
/// The size sets the corners, the text size and the padding. Size, lay out and
/// fill the panel like a `div`. Styles that you set replace the styles of the
/// panel.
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
    /// Creates an empty panel of the medium size.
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

    /// Creates a note, which is a pill with one line of text.
    #[track_caller]
    pub fn note(text: impl IntoElement) -> Self {
        Self::new()
            .rounded_full()
            .py(panel::NOTE_PADDING_Y)
            .child(text)
    }

    /// Creates a menu.
    ///
    /// A menu has no padding, because its rows have their own. It blocks the
    /// mouse, as with [`occlude`](Self::occlude).
    #[track_caller]
    pub fn menu() -> Self {
        Self {
            corners: radius::MENU,
            padding: [px(0.); 3],
            ..Self::new().occlude()
        }
    }

    /// Creates the card of a modal [`Sheet`](super::Sheet).
    ///
    /// The card is [`sheet::WIDTH`] wide, or narrower if there is less space.
    /// Its children are in a column.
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

    /// Makes the content scroll vertically if it is taller than the panel.
    ///
    /// Limit the height of the panel, for example with `max_h`. The content is
    /// clipped at the padding, so the corners of the panel stay visible.
    pub fn scrollable(mut self) -> Self {
        self.scrollable = true;
        self
    }

    /// Names the panel.
    ///
    /// Tests find the panel by this name. The name also identifies the scroll
    /// position. If the same line of code draws several scrollable panels in
    /// one parent, give each panel its own name. Without names, they all
    /// scroll together.
    pub fn id(mut self, name: impl Into<SharedString>) -> Self {
        let name = name.into();
        self.id = name.clone().into();
        self.name = Some(name);
        self
    }

    /// Blocks the mouse, so that clicks and hovers do not reach what is under
    /// the panel.
    ///
    /// Use it for menus and sheets. Do not use it for notes, because the area
    /// under a note must still react to the mouse.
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
