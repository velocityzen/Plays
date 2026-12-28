//! The parts that the panes share: cards with rows, sliders, and the function
//! that changes a setting. A row has a label, a control, and an optional
//! description (`ui::components::form`).

use std::ops::RangeInclusive;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Corner, Entity, Focusable, KeyDownEvent, SharedString, Subscription,
    Window, div, point, rgb, transparent_black,
};

use serde::Serialize;
use serde_json::json;

use super::SettingsView;
use crate::api::{self, Invocation};
use crate::settings::fields::{self, Field, Kind};
use crate::settings::{Rgb, Save, Settings};
use ui::components::{
    Button, FormGroup, FormRow, LabeledSlider, MenuRow, Panel, Popover, Slide, Slider,
};
use ui::focus::{self, KeyFocus};
use ui::text_input::{Edited, TextInput};
use ui::theme::Theme;
use ui::theme::settings::{MENU_TOP, SELECT_WIDTH, SWATCH};
use ui::theme::{controls, menu};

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

/// The field a setting of text is typed in, while its pane shows: what's
/// typed is taken once it loses the keys, or as its pane has Return do.
pub(super) struct TypedField {
    pub(super) input: Entity<TextInput>,
    /// The setting, as it was when it last showed it.
    shown: Option<String>,
    /// Takes what's typed as it loses the keys, and draws the pane again
    /// as it's typed.
    _changes: [Subscription; 2],
}

impl TypedField {
    /// Empty, showing `placeholder`; `take` sets the setting to what's
    /// typed.
    pub(super) fn new(
        placeholder: impl Into<SharedString>,
        take: fn(&mut SettingsView, &mut Context<SettingsView>),
        window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Self {
        let input = cx.new(|cx| TextInput::new(placeholder, cx));
        let focus = input.focus_handle(cx);
        let blurred = cx.on_blur(&focus, window, move |view, _, cx| take(view, cx));
        let typed = cx.subscribe(&input, |_, _, _: &Edited, cx| cx.notify());
        Self {
            input,
            shown: None,
            _changes: [blurred, typed],
        }
    }

    /// Show `value`, what the setting is, as it changes: not what's typed,
    /// while it's typed.
    pub(super) fn show(&mut self, value: &str, cx: &mut App) -> Entity<TextInput> {
        if self.shown.as_deref() != Some(value) {
            self.shown = Some(value.to_owned());
            let value = value.to_owned();
            (self.input).update(cx, |input, cx| input.set_text(value, cx));
        }
        self.input.clone()
    }

    /// What's typed.
    pub(super) fn typed<'a>(&self, cx: &'a App) -> &'a str {
        self.input.read(cx).text()
    }
}

/// Rows on one card, under an optional heading, which the search narrows
/// (`search::narrow`).
pub(super) struct Group {
    pub(super) title: Option<&'static str>,
    pub(super) rows: Vec<Row>,
}

impl Group {
    /// Its card, under its heading.
    pub(super) fn into_element(self) -> AnyElement {
        let group = FormGroup::new().children(self.rows.into_iter().map(|row| row.element));
        match self.title {
            Some(title) => group.title(title).into_any_element(),
            None => group.into_any_element(),
        }
    }
}

/// Rows on one card, under an optional heading.
pub(super) fn group(title: Option<&'static str>, rows: Vec<Row>) -> Group {
    Group { title, rows }
}

/// A row of a group, and the text the search finds it by.
pub(super) struct Row {
    pub(super) element: AnyElement,
    pub(super) text: Vec<SharedString>,
}

impl Row {
    /// `element`, other than a label and its control, found by `text`.
    pub(super) fn custom(
        element: impl IntoElement,
        text: impl IntoIterator<Item = impl Into<SharedString>>,
    ) -> Self {
        Self {
            element: element.into_any_element(),
            text: text.into_iter().map(Into::into).collect(),
        }
    }

    /// The row, found by `more` too.
    pub(super) fn found_by(
        mut self,
        more: impl IntoIterator<Item = impl Into<SharedString>>,
    ) -> Self {
        self.text.extend(more.into_iter().map(Into::into));
        self
    }

    /// The row inside what `wrap` puts it in, found by the same.
    pub(super) fn wrapped(self, wrap: impl FnOnce(AnyElement) -> AnyElement) -> Self {
        Self {
            element: wrap(self.element),
            text: self.text,
        }
    }
}

/// A row: its label, and `hint` under it, and its control; found by both.
pub(super) fn row(
    label: impl Into<SharedString>,
    hint: Option<SharedString>,
    control: impl IntoElement,
) -> Row {
    let label = label.into();
    let text = std::iter::once(label.clone()).chain(hint.clone()).collect();
    Row {
        element: FormRow::new(label, control).hint(hint).into_any_element(),
        text,
    }
}

/// A row for `field`, labeled with its title; found by its choices'
/// names too.
pub(super) fn row_for(
    field: &'static Field,
    hint: Option<SharedString>,
    control: impl IntoElement,
) -> Row {
    let row = row(field.title.as_ref().to_owned(), hint, control);
    match field.kind {
        Kind::Choice(choices) => row.found_by(choices().into_iter().map(|(_, name)| name)),
        _ => row,
    }
}

/// The button that shows which of `options` `field` is, and opens the menu
/// of them, as wide as itself.
pub(super) fn select<T: Copy + PartialEq + Serialize + 'static>(
    view: &SettingsView,
    id: &'static str,
    field: &'static Field,
    options: &'static [(T, &'static str)],
    picked: T,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let options = options.iter().map(|&(option, name)| (option, name.into()));
    select_of(view, id, field, options.collect(), &picked, cx)
}

/// As [`select`], of `options` that aren't always the same. The menu scrolls
/// where they're many.
pub(super) fn select_of<T: Clone + PartialEq + Serialize + 'static>(
    view: &SettingsView,
    id: &'static str,
    field: &'static Field,
    options: Vec<(T, SharedString)>,
    picked: &T,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let name = (options.iter())
        .find(|(option, _)| option == picked)
        .map_or_else(SharedString::default, |(_, name)| name.clone());
    let open = view.selects.get(id).copied().unwrap_or_default();
    Popover::new(
        SharedString::from(format!("{id}-backdrop")),
        Button::new(id, name)
            .icon_right("chevron-up-down")
            .w(SELECT_WIDTH)
            .on_click(cx.listener(move |view, _, _, cx| view.open_select(id, true, cx))),
    )
    .anchor(Corner::TopRight, point(SELECT_WIDTH, MENU_TOP))
    .when(open.is_visible(cx), |this| {
        let rows = options.into_iter().map(|(option, name)| {
            MenuRow::new(SharedString::from(format!("{id}-{name}")), name)
                .checked(option == *picked)
                .mx_1()
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.open_select(id, false, cx);
                    set(field, option.clone(), cx);
                }))
        });
        let rows = div()
            .id(SharedString::from(format!("{id}-options")))
            .max_h(menu::MAX_HEIGHT)
            .overflow_y_scroll()
            .py(menu::PADDING)
            .children(rows);
        let menu = Panel::menu().w(SELECT_WIDTH).child(rows);
        this.menu(menu, open)
    })
    .on_dismiss(cx.listener(move |view, _, _, cx| view.open_select(id, false, cx)))
    .into_any_element()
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
    swatches_of(id, field, colors, selected, |color| color)
}

/// A row of swatches to pick one of `choices` from, each painted as
/// `paint` has it, `selected` ringed, for `field`. Tests find each by
/// `id` and its name: `icon-color-Blue`.
pub(super) fn swatches_of<T: Copy + PartialEq + Serialize + 'static>(
    id: &'static str,
    field: &'static Field,
    choices: &'static [(T, &'static str)],
    selected: T,
    paint: fn(T) -> Rgb,
) -> AnyElement {
    Swatches {
        id,
        field,
        choices,
        selected,
        paint,
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct Swatches<T: Copy + PartialEq + Serialize + 'static> {
    id: &'static str,
    field: &'static Field,
    choices: &'static [(T, &'static str)],
    selected: T,
    paint: fn(T) -> Rgb,
}

impl<T: Copy + PartialEq + Serialize + 'static> RenderOnce for Swatches<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            field,
            choices,
            selected,
            paint,
        } = self;
        let theme = Theme::get(window, cx);
        // A tab stop as a whole, ← and → picking the color before or after
        // the one picked.
        let stop = focus::tab_stop_handle(id, window, cx);
        let at = choices.iter().position(|&(choice, _)| choice == selected);
        let arrows = move |event: &KeyDownEvent, _: &mut Window, cx: &mut App| {
            let by: isize = match event.keystroke.key.as_str() {
                _ if event.keystroke.modifiers.modified() => return,
                "left" | "up" => -1,
                "right" | "down" => 1,
                _ => return,
            };
            cx.stop_propagation();
            let next = at.map_or(0, |at| at.saturating_add_signed(by));
            if let Some(&(choice, _)) = choices.get(next).filter(|_| Some(next) != at) {
                set(field, choice, cx);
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
            .children(choices.iter().enumerate().map(|(index, &(choice, name))| {
                div()
                    .id((id, index))
                    .debug_selector(move || format!("{id}-{name}"))
                    .flex_none()
                    .size(SWATCH)
                    .p(controls::INNER_PADDING)
                    .rounded_full()
                    .border_2()
                    .border_color(if choice == selected {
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
                            .bg(rgb(paint(choice).0)),
                    )
                    .on_click(move |_, _, cx| set(field, choice, cx))
            }))
            .key_focus(stop.as_ref(), Some(SWATCH / 2.), window, cx)
    }
}

#[cfg(test)]
#[path = "tests/form.rs"]
mod tests;
