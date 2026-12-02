//! A form's parts, as Settings lays its panes out: a group of rows on a
//! card under its heading, a row with its label, hint and control, and a
//! slider with its value beside it.

use gpui::prelude::*;
use gpui::{AnyElement, App, SharedString, Window, div};

use super::{Card, Slider};
use crate::ui::theme::Theme;
use crate::ui::theme::settings::{SLIDER_VALUE_WIDTH, SLIDER_WIDTH};
use crate::ui::theme::text::TextStyle;

/// Rows on one card, a hairline between each, under an optional heading.
#[derive(IntoElement, Default)]
pub struct FormGroup {
    title: Option<SharedString>,
    rows: Vec<AnyElement>,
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
        div()
            .flex()
            .flex_col()
            .gap_2()
            .when_some(self.title, |this, title| {
                this.child(div().px_1().text_heading().child(title))
            })
            .child(Card::new().flex().flex_col().children(rows))
    }
}

/// A row of a form: its label, and a hint under it, at the start, and its
/// control at the end.
#[derive(IntoElement)]
pub struct FormRow {
    label: SharedString,
    hint: Option<SharedString>,
    control: AnyElement,
}

impl FormRow {
    pub fn new(label: impl Into<SharedString>, control: impl IntoElement) -> Self {
        Self {
            label: label.into(),
            hint: None,
            control: control.into_any_element(),
        }
    }

    /// Said under its label, dimmer.
    pub fn hint(mut self, hint: Option<impl Into<SharedString>>) -> Self {
        self.hint = hint.map(Into::into);
        self
    }
}

impl RenderOnce for FormRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .px_3()
            .py_2p5()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .min_w_0()
                    .child(div().text_sm().child(self.label))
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
