//! What the panes are made of: cards of rows, each a label (and a hint)
//! with a control (`ui::components::form`), and the sliders over a
//! setting they share; and setting a setting, as every control does.

use std::ops::RangeInclusive;

use gpui::prelude::*;
use gpui::{AnyElement, App, SharedString, div, rgb, transparent_black};

use serde::Serialize;
use serde_json::json;

use super::SettingsView;
use crate::api::{self, Invocation};
use crate::settings::{Rgb, Settings, fields};
use crate::ui::components::{FormGroup, FormRow, LabeledSlider, Slide, Slider};
use crate::ui::theme::Theme;
use crate::ui::theme::controls;
use crate::ui::theme::settings::SWATCH;

pub(super) fn update_settings(cx: &mut App, save: bool, change: impl FnOnce(&mut Settings)) {
    Settings::update(cx, save, change);
}

/// Set the setting `key` to `value` with `app.settings.set`, once the event is
/// handled, as every control does.
pub(super) fn set(key: impl Into<String>, value: impl Serialize, cx: &mut App) {
    let args = json!({"key": key.into(), "value": value});
    api::dispatch(Invocation::new("app.settings.set").with_args(args), cx);
}

/// Put the setting `key` back as Plays starts it out, with `app.settings.reset`.
pub(super) fn reset(key: &str, cx: &mut App) {
    api::dispatch(
        Invocation::new("app.settings.reset").with_args(json!({"key": key})),
        cx,
    );
}

/// What a slider over the setting `key` does as it moves to `value`: shows
/// it there while dragged, without saving, and sets it once let go.
pub(super) fn slide(key: &'static str, value: impl Serialize, slide: Slide, cx: &mut App) {
    if slide == Slide::End {
        set(key, value, cx);
        return;
    }
    let Ok(value) = serde_json::to_value(value) else {
        return;
    };
    Settings::update(cx, false, |settings| {
        if let Some(field) = fields::find(key, &[])
            && let Ok(moved) = fields::with(settings, &field, value, &[])
        {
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

/// A slider over the setting `key`, from none to all, shown as a
/// percentage.
pub(super) fn percent_slider(
    view: &mut SettingsView,
    id: &'static str,
    key: &'static str,
    value: f32,
) -> AnyElement {
    range_slider(view, id, key, value, 0.0..=1.0, 100.0)
}

/// A slider over the setting `key`, across `range`, shown as a
/// percentage, that moves in steps of `1 / steps` so it lands on round
/// numbers.
pub(super) fn range_slider(
    view: &mut SettingsView,
    id: &'static str,
    key: &'static str,
    value: f32,
    range: RangeInclusive<f32>,
    steps: f32,
) -> AnyElement {
    let (low, high) = (*range.start(), *range.end());
    let position = (value - low) / (high - low);
    labeled_slider(
        Slider::new(id, position, view.drag(id)).on_change(move |event, _, cx| {
            let value = ((low + event.value * (high - low)) * steps).round() / steps;
            slide(key, value, event.slide, cx);
        }),
        format!("{}%", (value * 100.0).round()),
    )
}

/// A slider with its value shown next to it.
pub(super) fn labeled_slider(slider: Slider, value: String) -> AnyElement {
    LabeledSlider::new(slider, value).into_any_element()
}

/// A row of `colors` to pick one from, `selected` ringed, for the setting
/// `key`.
pub(super) fn swatches(
    id: &'static str,
    key: &'static str,
    colors: &'static [(Rgb, &str)],
    selected: Rgb,
    theme: &Theme,
) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .gap_1()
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
                .on_click(move |_, _, cx| set(key, color, cx))
        }))
        .into_any_element()
}
