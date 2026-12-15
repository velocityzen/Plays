//! A form's parts, as Settings lays its panes out: a group of rows on a
//! card under its heading, a row with its label, hint and control, and a
//! slider with its value beside it.

use gpui::prelude::*;
use gpui::{AnyElement, App, SharedString, Window, div};

use super::{Card, ComponentSize, Sizable, Slider};
use crate::ui::theme::Theme;
use crate::ui::theme::settings::{SLIDER_VALUE_WIDTH, SLIDER_WIDTH};
use crate::ui::theme::text::TextStyle;

/// Rows on one card, a hairline between each, under an optional heading.
/// Small, its heading and its card's corners are smaller.
#[derive(IntoElement, Default)]
pub struct FormGroup {
    title: Option<SharedString>,
    rows: Vec<AnyElement>,
    size: ComponentSize,
}

impl FormGroup {
    pub fn new() -> Self {
        Self::default()
    }

    /// The heading above its card.
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }
}

impl Sizable for FormGroup {
    fn with_size(mut self, size: ComponentSize) -> Self {
        self.size = size;
        self
    }
}

impl ParentElement for FormGroup {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.rows.extend(elements);
    }
}

impl RenderOnce for FormGroup {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let rows = self.rows.into_iter().enumerate().map(|(index, row)| {
            div()
                .when(index > 0, |this| {
                    this.border_t_1().border_color(theme.border)
                })
                .child(row)
        });
        let small = self.size == ComponentSize::Small;
        div()
            .flex()
            .flex_col()
            .map(|this| if small { this.gap_1p5() } else { this.gap_2() })
            .when_some(self.title, |this, title| {
                let heading = div().px_1().child(title);
                this.child(if small {
                    heading.text_label()
                } else {
                    heading.text_heading()
                })
            })
            .child(
                Card::new()
                    .with_size(self.size)
                    .flex()
                    .flex_col()
                    .children(rows),
            )
    }
}

/// A row of a form: its label, and a hint under it, at the start, and its
/// control at the end. Small, its label is smaller, and so is the room
/// around it.
#[derive(IntoElement)]
pub struct FormRow {
    label: SharedString,
    hint: Option<SharedString>,
    control: AnyElement,
    size: ComponentSize,
}

impl FormRow {
    pub fn new(label: impl Into<SharedString>, control: impl IntoElement) -> Self {
        Self {
            label: label.into(),
            hint: None,
            control: control.into_any_element(),
            size: ComponentSize::default(),
        }
    }

    /// Said under its label, dimmer.
    pub fn hint(mut self, hint: Option<impl Into<SharedString>>) -> Self {
        self.hint = hint.map(Into::into);
        self
    }
}

impl Sizable for FormRow {
    fn with_size(mut self, size: ComponentSize) -> Self {
        self.size = size;
        self
    }
}

impl RenderOnce for FormRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let small = self.size == ComponentSize::Small;
        let label = div().child(self.label);
        div()
            .flex()
            .items_center()
            .justify_between()
            .map(|this| {
                if small {
                    this.gap_3().px_2p5().py_1p5()
                } else {
                    this.gap_4().px_3().py_2p5()
                }
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .min_w_0()
                    .child(if small {
                        label.text_xs()
                    } else {
                        label.text_sm()
                    })
                    .when_some(self.hint, |this, hint| {
                        this.child(div().text_xs().text_color(theme.text_muted).child(hint))
                    }),
            )
            .child(self.control)
    }
}

/// A slider with its value shown next to it.
#[derive(IntoElement)]
pub struct LabeledSlider {
    slider: Slider,
    value: SharedString,
}

impl LabeledSlider {
    pub fn new(slider: Slider, value: impl Into<SharedString>) -> Self {
        Self {
            slider,
            value: value.into(),
        }
    }
}

impl RenderOnce for LabeledSlider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .w(SLIDER_WIDTH)
            .child(self.slider)
            .child(
                div()
                    .w(SLIDER_VALUE_WIDTH)
                    .flex_none()
                    .text_right()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child(self.value),
            )
    }
}

#[cfg(test)]
#[path = "tests/form.rs"]
mod tests;
