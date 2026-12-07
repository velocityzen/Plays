//! What the panes are made of: cards of rows, each a label (and a hint)
//! with a control (`ui::components::form`), and the sliders over a
//! setting they share; and setting a setting, as every control does.

use std::ops::RangeInclusive;

use gpui::prelude::*;
use gpui::{AnyElement, App, KeyDownEvent, SharedString, Window, div, rgb, transparent_black};

use serde::Serialize;
use serde_json::json;

use super::SettingsView;
use crate::api::{self, Invocation};
use crate::settings::fields::{self, Field};
use crate::settings::{Rgb, Save, Settings};
use crate::ui::components::{FormGroup, FormRow, LabeledSlider, Slide, Slider};
use crate::ui::focus::{self, KeyFocus};
use crate::ui::theme::Theme;
use crate::ui::theme::controls;
use crate::ui::theme::settings::SWATCH;

/// Set `field` to `value` with `app.settings.set`, once the event is
/// handled, as every control does.
pub(super) fn set(field: &Field, value: impl Serialize, cx: &mut App) {
    let args = json!({"key": field.key, "value": value});
    api::dispatch(Invocation::new("app.settings.set").with_args(args), cx);
}

/// Put `field` back as Plays starts it out, with `app.settings.reset`.
pub(super) fn reset(field: &Field, cx: &mut App) {
    api::dispatch(
        Invocation::new("app.settings.reset").with_args(json!({"key": field.key})),
        cx,
    );
}

/// What a slider over `field` does as it moves to `value`: shows it there
/// while dragged, without saving, and sets it once let go.
pub(super) fn slide(field: &Field, value: impl Serialize, slide: Slide, cx: &mut App) {
    if slide == Slide::End {
        set(field, value, cx);
        return;
    }
    let Ok(value) = serde_json::to_value(value) else {
        return;
    };
    Settings::update(cx, Save::Later, |settings| {
        if let Ok(moved) = fields::with(settings, field, value, &[]) {
            *settings = moved;
        }
    });
}

/// Rows on one card, under an optional heading.
pub(super) fn group(title: Option<&'static str>, rows: Vec<AnyElement>) -> AnyElement {
    let group = FormGroup::new().children(rows);
    match title {
        Some(title) => group.title(title).into_any_element(),
        None => group.into_any_element(),
    }
}

/// A row: its label, and `hint` under it, and its control.
pub(super) fn row(
    label: impl Into<SharedString>,
    hint: Option<SharedString>,
    control: impl IntoElement,
) -> AnyElement {
    FormRow::new(label, control).hint(hint).into_any_element()
}

/// A row for `field`, labeled with its title.
pub(super) fn row_for(
    field: &'static Field,
    hint: Option<SharedString>,
    control: impl IntoElement,
) -> AnyElement {
    row(field.title.as_ref(), hint, control)
}

/// A slider over `field`, from none to all, shown as a percentage.
pub(super) fn percent_slider(
    view: &mut SettingsView,
    id: &'static str,
    field: &'static Field,
    value: f32,
) -> AnyElement {
    range_slider(view, id, field, value, 0.0..=1.0, 100.0)
}

/// A slider over `field`, across `range`, shown as a percentage, that
/// moves in steps of `1 / steps` so it lands on round numbers.
pub(super) fn range_slider(
    view: &mut SettingsView,
    id: &'static str,
    field: &'static Field,
    value: f32,
    range: RangeInclusive<f32>,
    steps: f32,
) -> AnyElement {
    let (low, high) = (*range.start(), *range.end());
    let position = (value - low) / (high - low);
    labeled_slider(
        Slider::new(id, position, view.drag(id)).on_change(move |event, _, cx| {
            let value = ((low + event.value * (high - low)) * steps).round() / steps;
            slide(field, value, event.slide, cx);
        }),
        format!("{}%", (value * 100.0).round()),
    )
}

/// A slider with its value shown next to it.
pub(super) fn labeled_slider(slider: Slider, value: String) -> AnyElement {
    LabeledSlider::new(slider, value).into_any_element()
}

/// A row of `colors` to pick one from, `selected` ringed, for `field`.
pub(super) fn swatches(
    id: &'static str,
    field: &'static Field,
    colors: &'static [(Rgb, &'static str)],
    selected: Rgb,
) -> AnyElement {
    Swatches {
        id,
        field,
        colors,
        selected,
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct Swatches {
    id: &'static str,
    field: &'static Field,
    colors: &'static [(Rgb, &'static str)],
    selected: Rgb,
}

impl RenderOnce for Swatches {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            field,
            colors,
            selected,
        } = self;
        let theme = Theme::get(window, cx);
        // A tab stop as a whole, ← and → picking the color before or after
        // the one picked.
        let stop = focus::stop(id, window, cx);
        let at = colors.iter().position(|&(color, _)| color == selected);
        let arrows = move |event: &KeyDownEvent, _: &mut Window, cx: &mut App| {
            let by: isize = match event.keystroke.key.as_str() {
                _ if event.keystroke.modifiers.modified() => return,
                "left" | "up" => -1,
                "right" | "down" => 1,
                _ => return,
            };
            cx.stop_propagation();
            let next = at.map_or(0, |at| at.saturating_add_signed(by));
            if let Some(&(color, _)) = colors.get(next).filter(|_| Some(next) != at) {
                set(field, color, cx);
            }
        };
        div()
            .id(id)
            // Tests find the row by its id.
            .debug_selector(move || id.into())
            .flex()
            .flex_none()
            .gap_1()
            .on_key_down(arrows)
            .children(colors.iter().enumerate().map(|(index, &(color, _))| {
                div()
                    .id((id, index))
                    .flex_none()
                    .size(SWATCH)
                    .p(controls::INNER_PADDING)
                    .rounded_full()
                    .border_2()
                    .border_color(if color == selected {
                        theme.accent
                    } else {
                        transparent_black()
                    })
                    .cursor_pointer()
                    .child(
                        div()
                            .size_full()
                            .rounded_full()
                            .border_1()
                            .border_color(theme.border)
                            .bg(rgb(color.0)),
                    )
                    .on_click(move |_, _, cx| set(field, color, cx))
            }))
            .key_focus(stop.as_ref(), Some(SWATCH / 2.), window, cx)
    }
}

#[cfg(test)]
#[path = "tests/form.rs"]
mod tests;
