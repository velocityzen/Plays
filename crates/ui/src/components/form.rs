//! The parts of a form, such as a settings pane.
//!
//! A [`FormGroup`] is a card with rows and an optional heading. A [`FormRow`]
//! is a label with a control. A [`LabeledSlider`] is a slider with its value.

use gpui::prelude::*;
use gpui::{AnyElement, App, ElementId, SharedString, Window, div};

use super::{Card, ComponentSize, Icon, Sizable, Slider};
use crate::focus::{self, KeyFocus};
use crate::theme::Theme;
use crate::theme::controls::BUTTON_ICON;
use crate::theme::radius;
use crate::theme::settings::{SLIDER_VALUE_WIDTH, SLIDER_WIDTH};
use crate::theme::text::TextStyle;

/// A card with rows, and an optional heading above it.
///
/// A thin line separates the rows. In the small size, the heading and the
/// corners of the card are smaller. The user can open and close a group that
/// is [`foldable`](Self::foldable).
#[derive(IntoElement, Default)]
pub struct FormGroup {
    title: Option<SharedString>,
    rows: Vec<AnyElement>,
    size: ComponentSize,
    fold: Option<Fold>,
}

/// What's told whether a group is to be open.
type ToggleHandler = Box<dyn Fn(&bool, &mut Window, &mut App) + 'static>;

/// What opens and closes a group: its heading, as it's named for tests,
/// whether it's open, and what's told whether it's to be.
struct Fold {
    id: ElementId,
    open: bool,
    on_toggle: ToggleHandler,
}

impl FormGroup {
    /// Creates an empty group without a heading. Add the rows as children.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the heading above the card.
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Lets the user open and close the group with its heading.
    ///
    /// A chevron before the heading shows whether the group is open. A closed
    /// group shows only the heading.
    ///
    /// The group does not keep the state. `open` says whether it is open now.
    /// A click on the heading calls `on_toggle` with the new value, so store
    /// it and draw the group again. In a window with keyboard navigation,
    /// Space and Return do the same.
    ///
    /// `id` is the element id of the heading. In tests, the debug selector of
    /// the heading is `id`, and the selector of the rows is `{id}-rows`.
    pub fn foldable(
        mut self,
        id: impl Into<ElementId>,
        open: bool,
        on_toggle: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.fold = Some(Fold {
            id: id.into(),
            open,
            on_toggle: Box::new(on_toggle),
        });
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
        let text = |heading: gpui::Div| {
            if small {
                heading.text_label()
            } else {
                heading.text_heading()
            }
        };
        let open = self.fold.as_ref().is_none_or(|fold| fold.open);
        let rows = Card::new()
            .with_size(self.size)
            .flex()
            .flex_col()
            .children(rows);
        let (heading, rows) = match self.fold {
            None => (
                self.title
                    .map(|title| text(div().px_1().child(title)).into_any_element()),
                rows.into_any_element(),
            ),
            Some(Fold {
                id,
                open,
                on_toggle,
            }) => {
                let stop = focus::tab_stop_handle(id.clone(), window, cx);
                let selector = id.to_string();
                // Dim till the mouse is over it, which lights it as it
                // does a button. Its chevron has a color of its own, which
                // a hover's style doesn't set, so whether it's over it is
                // kept.
                let over = window.use_keyed_state(
                    SharedString::from(format!("{selector}-over")),
                    cx,
                    |_, _| false,
                );
                let color = if *over.read(cx) {
                    theme.text
                } else {
                    theme.text_muted
                };
                let lit = theme.surface_hover;
                let chevron = Icon::new(if open {
                    "chevron-down"
                } else {
                    "chevron-right"
                })
                .size(self.size.pick(BUTTON_ICON))
                .color(color);
                let heading = text(div())
                    .id(id)
                    .debug_selector({
                        let selector = selector.clone();
                        move || selector
                    })
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_1()
                    .py_0p5()
                    .rounded(self.size.pick(radius::CONTROL))
                    .text_color(color)
                    .cursor_pointer()
                    .hover(move |style| style.bg(lit))
                    .on_hover(move |&now, _, cx| {
                        over.update(cx, |over, cx| {
                            *over = now;
                            cx.notify();
                        });
                    })
                    .on_click(move |_, window, cx| on_toggle(&!open, window, cx))
                    .child(chevron)
                    .children(self.title)
                    .key_focus(
                        stop.as_ref(),
                        Some(self.size.pick(radius::CONTROL)),
                        window,
                        cx,
                    );
                let rows = div()
                    .debug_selector(move || format!("{selector}-rows"))
                    .child(rows);
                (Some(heading.into_any_element()), rows.into_any_element())
            }
        };
        div()
            .flex()
            .flex_col()
            .map(|this| if small { this.gap_1p5() } else { this.gap_2() })
            .children(heading)
            .when(open, |this| this.child(rows))
    }
}

/// A row with a label at the start and a control at the end.
///
/// A row can also show a hint under the label. In the small size, the label
/// and the space around it are smaller.
#[derive(IntoElement)]
pub struct FormRow {
    label: SharedString,
    hint: Option<SharedString>,
    control: AnyElement,
    size: ComponentSize,
}

impl FormRow {
    /// Creates a row with a label and a control, without a hint.
    pub fn new(label: impl Into<SharedString>, control: impl IntoElement) -> Self {
        Self {
            label: label.into(),
            hint: None,
            control: control.into_any_element(),
            size: ComponentSize::default(),
        }
    }

    /// Sets the hint, a dimmer text under the label. `None` shows no hint.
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

/// A slider with its value next to it.
#[derive(IntoElement)]
pub struct LabeledSlider {
    slider: Slider,
    value: SharedString,
}

impl LabeledSlider {
    /// Creates a slider with a value.
    ///
    /// `value` is the text to show. It does not follow the slider, so pass the
    /// new text each time that you draw the slider.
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
