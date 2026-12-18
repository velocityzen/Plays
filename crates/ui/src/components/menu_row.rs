use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, Refineable, SharedString, StyleRefinement, Window, div,
    white,
};

use super::{ClickHandler, ComponentSize, Sizable};
use crate::focus::{self, KeyFocus};
use crate::theme::controls;
use crate::theme::menu::{CHECK_WIDTH, ROW_HEIGHT, ROW_PADDING};
use crate::theme::{Theme, overlay, radius};

/// Rows light up as a whole, details included.
const GROUP: &str = "menu-row";

/// A row in a menu: a check if it is the one picked, its name, cut short
/// if need be, and a detail after it, dimmer. One that can be clicked
/// lights up in the accent color while hovered, and while keys are on it:
/// in a window Tab goes through, it's a tab stop, Space or Return picking
/// it, unless its menu keeps which row the keys are at (`lit`). Place it
/// like a `div`; styles set on it win over its own.
#[derive(IntoElement)]
pub struct MenuRow {
    id: ElementId,
    label: SharedString,
    checked: bool,
    /// Whether room is kept before the name for the check.
    checkable: bool,
    detail: Option<AnyElement>,
    overlay: bool,
    /// Lit by its menu, which keeps which row the keys are at.
    lit: Option<bool>,
    size: ComponentSize,
    on_click: Option<ClickHandler>,
    style: StyleRefinement,
}

impl MenuRow {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            checked: false,
            checkable: true,
            detail: None,
            overlay: false,
            lit: None,
            size: ComponentSize::Medium,
            on_click: None,
            style: StyleRefinement::default(),
        }
    }

    /// Shows the check: it is the one picked.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    /// Never checked, as in a menu that adds what's picked: the name
    /// starts where the check would be, in line with what's above it.
    pub fn uncheckable(mut self) -> Self {
        self.checkable = false;
        self
    }

    /// After the name, in the dimmer color, such as a track's codec or a
    /// font's sample.
    pub fn detail(mut self, detail: impl IntoElement) -> Self {
        self.detail = Some(detail.into_any_element());
        self
    }

    /// Colors for drawing over video, which is dark in both themes.
    pub fn overlay(mut self) -> Self {
        self.overlay = true;
        self
    }

    /// Lit as while hovered, the keys being on it, where its menu keeps
    /// which row they're at; it's no tab stop then.
    pub fn lit(mut self, lit: bool) -> Self {
        self.lit = Some(lit);
        self
    }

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
        let muted = if self.overlay {
            overlay::text_muted()
        } else {
            theme.text_muted
        };
        let accent = theme.accent;
        let size = self.size;
        let clickable = self.on_click.is_some();
        // Tests find a row by its id.
        let selector = self.id.clone();
        let stop = (clickable && self.lit.is_none())
            .then(|| focus::stop(self.id.clone(), window, cx))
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
                    .hover(move |style| style.bg(accent).text_color(white()))
                    .on_click(handler)
            })
            .when(lit, |this| {
                // Tests find the row the keys are on as "lit", by a mark
                // that only test builds make.
                let mark = cfg!(any(test, feature = "testing"))
                    .then(|| div().debug_selector(|| "lit".into()).absolute().inset_0());
                this.bg(accent).text_color(white()).children(mark)
            })
            .key_focus(stop.as_ref(), None, window, cx);
        row.style().refine(&self.style);
        row
    }
}
