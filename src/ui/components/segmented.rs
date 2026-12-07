use std::rc::Rc;

use gpui::prelude::*;
use gpui::{App, ElementId, KeyDownEvent, Window, div};

use super::{ComponentSize, Sizable};
use crate::ui::focus::{self, KeyFocus};
use crate::ui::theme::controls::{DISABLED, HEIGHT, INNER_PADDING, PADDING};
use crate::ui::theme::{Theme, radius};

type SelectHandler<T> = Rc<dyn Fn(&T, &mut Window, &mut App) + 'static>;

/// A row of mutually exclusive choices, as high as a button of its size.
#[derive(IntoElement)]
pub struct Segmented<T: Copy + PartialEq + 'static> {
    id: ElementId,
    options: Vec<(T, &'static str)>,
    selected: T,
    size: ComponentSize,
    disabled: bool,
    on_select: Option<SelectHandler<T>>,
}

impl<T: Copy + PartialEq + 'static> Segmented<T> {
    /// `options` pairs each value with its label.
    pub fn new(id: impl Into<ElementId>, options: &[(T, &'static str)], selected: T) -> Self {
        Self {
            id: id.into(),
            options: options.to_vec(),
            selected,
            size: ComponentSize::Medium,
            disabled: false,
            on_select: None,
        }
    }

    /// Dimmed, and clicks do nothing.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Called with the value of the choice that was clicked.
    pub fn on_select(mut self, handler: impl Fn(&T, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl<T: Copy + PartialEq + 'static> Sizable for Segmented<T> {
    fn with_size(mut self, size: ComponentSize) -> Self {
        self.size = size;
        self
    }
}

impl<T: Copy + PartialEq + 'static> RenderOnce for Segmented<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let (text, muted, surface) = (theme.text, theme.text_muted, theme.surface);
        let selected = self.selected;
        let size = self.size;
        let enabled = !self.disabled;
        let on_select = self.on_select.filter(|_| enabled);
        let corner = size.pick(radius::ITEM);
        // Tests find the row by its id, and a choice as the row's id and
        // its label: "panels-Glass".
        let group = self.id.to_string();
        // A tab stop as a whole, ← and → picking the choice before or
        // after the one picked.
        let stop = on_select
            .is_some()
            .then(|| focus::stop(self.id.clone(), window, cx))
            .flatten();
        let values: Vec<T> = self.options.iter().map(|&(value, _)| value).collect();
        let whole = group.clone();
        let step = on_select.clone().map(|handler| {
            move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                let by: isize = match event.keystroke.key.as_str() {
                    _ if event.keystroke.modifiers.modified() => return,
                    "left" | "up" => -1,
                    "right" | "down" => 1,
                    _ => return,
                };
                cx.stop_propagation();
                let at = values.iter().position(|&value| value == selected);
                let next = at.map_or(0, |at| at.saturating_add_signed(by));
                if let Some(value) = values.get(next).filter(|_| Some(next) != at) {
                    handler(value, window, cx);
                }
            }
        });
        div()
            .id(self.id)
            .debug_selector(move || whole)
            .flex()
            .flex_none()
            .flex_wrap()
            .p(INNER_PADDING)
            .gap(INNER_PADDING)
            // Round about the segments' corners, the padding away.
            .superellipse(corner + INNER_PADDING)
            .bg(theme.surface_active)
            .when(!enabled, |this| this.opacity(DISABLED))
            .children(
                self.options
                    .into_iter()
                    .enumerate()
                    .map(|(index, (value, label))| {
                        let active = value == selected;
                        let group = group.clone();
                        size.text(div())
                            .id(index)
                            .debug_selector(move || format!("{group}-{label}"))
                            .flex()
                            .items_center()
                            .h(size.pick(HEIGHT) - INNER_PADDING * 2.)
                            .px(size.pick(PADDING))
                            .superellipse(corner)
                            .when(enabled, |this| this.cursor_pointer())
                            .when(active, |this| this.bg(surface).text_color(text).shadow_sm())
                            .when(!active, |this| {
                                this.text_color(muted).when(enabled, |this| {
                                    this.hover(move |style| style.text_color(text))
                                })
                            })
                            .when_some(on_select.clone(), |this, handler| {
                                this.on_click(move |_, window, cx| handler(&value, window, cx))
                            })
                            .child(label)
                    }),
            )
            .when_some(step, |this, step| this.on_key_down(step))
            .key_focus(stop.as_ref(), Some(corner + INNER_PADDING), window, cx)
    }
}

#[cfg(test)]
#[path = "tests/segmented.rs"]
mod tests;
