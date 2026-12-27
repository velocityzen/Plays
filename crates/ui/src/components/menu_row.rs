use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, Refineable, SharedString, StyleRefinement, Window, div,
    white,
};

use super::{ClickHandler, ComponentSize, Sizable};
use crate::focus::{self, KeyFocus};
use crate::theme::controls;
use crate::theme::menu::{CHECK_WIDTH, ROW_HEIGHT, ROW_PADDING};
use crate::theme::{Theme, radius};

/// Rows light up as a whole, details included.
const GROUP: &str = "menu-row";

/// A row in a menu.
///
/// A row shows a check mark if it is the current choice, then a label and an
/// optional detail in a dimmer color. If the label is too long, it is
/// truncated.
///
/// A row with a click handler is highlighted in the accent color while the
/// mouse is over it or it has the keyboard focus. In a window with keyboard
/// navigation, it is a tab stop, and Space or Return clicks it. If the menu
/// tracks the current row itself, use [`lit`](Self::lit) instead.
///
/// Place the row like a `div`. Styles that you set replace the styles of the
/// row.
#[derive(IntoElement)]
pub struct MenuRow {
    id: ElementId,
    label: SharedString,
    checked: bool,
    /// Whether room is kept before the name for the check.
    checkable: bool,
    detail: Option<AnyElement>,
    /// Lit by its menu, which keeps which row the keys are at.
    lit: Option<bool>,
    size: ComponentSize,
    on_click: Option<ClickHandler>,
    style: StyleRefinement,
}

impl MenuRow {
    /// Creates a row of the medium size, with an empty space for the check
    /// mark.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            checked: false,
            checkable: true,
            detail: None,
            lit: None,
            size: ComponentSize::Medium,
            on_click: None,
            style: StyleRefinement::default(),
        }
    }

    /// Sets whether the row shows a check mark, because it is the current
    /// choice.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    /// Removes the space for the check mark.
    ///
    /// Use it in a menu whose rows are never checked. The label then starts at
    /// the left side of the row.
    pub fn uncheckable(mut self) -> Self {
        self.checkable = false;
        self
    }

    /// Adds a detail after the label, in a dimmer color, such as the codec of
    /// a track.
    pub fn detail(mut self, detail: impl IntoElement) -> Self {
        self.detail = Some(detail.into_any_element());
        self
    }

    /// Sets whether the row is highlighted, for a menu that tracks the current
    /// row itself.
    ///
    /// After this call, the row is not a tab stop, also if `lit` is `false`.
    pub fn lit(mut self, lit: bool) -> Self {
        self.lit = Some(lit);
        self
    }

    /// Sets the function to call when the row is clicked.
    ///
    /// A row without a handler does not react to the mouse.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl Sizable for MenuRow {
    fn with_size(mut self, size: ComponentSize) -> Self {
        self.size = size;
        self
    }
}

impl Styled for MenuRow {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for MenuRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let (muted, selection) = (theme.text_muted, theme.selection);
        let size = self.size;
        let clickable = self.on_click.is_some();
        // Tests find a row by its id.
        let selector = self.id.clone();
        let stop = (clickable && self.lit.is_none())
            .then(|| focus::tab_stop_handle(self.id.clone(), window, cx))
            .flatten();
        let lit = self
            .lit
            .unwrap_or_else(|| stop.as_ref().is_some_and(|stop| stop.is_focused(window)));
        let mut row = size
            .text(div())
            .id(self.id)
            .debug_selector(move || selector.to_string())
            .flex()
            .items_center()
            .gap_1p5()
            .h(size.pick(ROW_HEIGHT))
            .px(size.pick(ROW_PADDING))
            .superellipse(size.pick(radius::ITEM))
            // A character rather than an icon, so it turns white with the
            // rest of the row.
            .when(self.checkable, |this| {
                this.child(
                    div()
                        .flex_none()
                        .w(size.pick(CHECK_WIDTH))
                        .when(self.checked, |this| this.child("✓")),
                )
            })
            .child(div().flex_1().min_w_0().truncate().child(self.label))
            .when_some(self.detail, |this, detail| {
                this.child(
                    div()
                        .flex_none()
                        .text_color(if lit {
                            white().opacity(controls::SECONDARY)
                        } else {
                            muted
                        })
                        .when(clickable, |this| {
                            this.group_hover(GROUP, |style| {
                                style.text_color(white().opacity(controls::SECONDARY))
                            })
                        })
                        .child(detail),
                )
            })
            .when_some(self.on_click, |this, handler| {
                this.group(GROUP)
                    .cursor_pointer()
                    .hover(move |style| style.bg(selection).text_color(white()))
                    .on_click(handler)
            })
            .when(lit, |this| {
                // Tests find the row the keys are on as "lit", by a mark
                // that only test builds make.
                let mark = cfg!(any(test, feature = "testing"))
                    .then(|| div().debug_selector(|| "lit".into()).absolute().inset_0());
                this.bg(selection).text_color(white()).children(mark)
            })
            .key_focus(stop.as_ref(), None, window, cx);
        row.style().refine(&self.style);
        row
    }
}

#[cfg(test)]
#[path = "tests/menu_row.rs"]
mod tests;
