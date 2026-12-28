//! The equalizer in the console window: its presets, and a slider for each
//! band.
//!
//! They show while the equalizer is on. The menu of the presets also saves the
//! bands as a preset of the user, and deletes such a preset.

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, AnyView, App, Context, Corner, Entity, SharedString, StyleRefinement, Subscription,
    Window, div, point,
};
use serde_json::json;

use super::console_window_view::ConsoleWindowView;
use crate::api::commands::equalizer::BAND_HERTZ;
use crate::api::{self, Invocation};
use crate::equalizer::{self, BAND_NAMES, Preset, gain_label};
use crate::settings::Settings;
use media::{BANDS, Bands, MAX_BAND_GAIN};
use ui::components::name_sheet::{NameEvent, NameSheet};
use ui::components::{
    Button, FormRow, MenuFade, MenuRow, Panel, Popover, Sizable, Slider, SliderEvent,
};
use ui::theme::Theme;
use ui::theme::console::{
    BAND_GAIN_WIDTH, BAND_LABEL_WIDTH, BAND_SNAP, FONT, PRESET_MENU_TOP, PRESET_MENU_WIDTH,
};
use ui::theme::menu;

/// How finely a slider sets a band, in decibels.
const STEP: f32 = 0.5;

/// What the controls of the equalizer keep between frames.
#[derive(Default)]
pub(super) struct EqualizerControls {
    /// Whether the slider of each band is being dragged.
    drags: [Rc<Cell<bool>>; BANDS],
    presets: MenuFade,
    /// The sheet that asks what to call a new preset.
    naming: Option<(Entity<NameSheet>, Subscription)>,
}

impl ConsoleWindowView {
    /// The preset that the bands are of, to pick another, and the bands.
    pub(super) fn equalizer(
        &self,
        bands: Bands,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> [AnyElement; 2] {
        [
            FormRow::new("Preset", self.preset_picker(bands, theme, cx))
                .small()
                .into_any_element(),
            self.bands(bands, theme, cx).into_any_element(),
        ]
    }

    /// The button that shows the preset of `bands`, and opens the menu of all
    /// of them.
    fn preset_picker(
        &self,
        bands: Bands,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let settings = cx.global::<Settings>();
        let picked = equalizer::preset_of(bands, &settings.equalizer_presets);
        let name = (picked.as_ref()).map_or("Custom", |preset| preset.name.as_str());
        let button = Button::new("equalizer-preset", name.to_owned())
            .small()
            .icon_right("chevron-up-down")
            .w(PRESET_MENU_WIDTH)
            .on_click(cx.listener(|this, _, _, cx| this.open_presets(true, cx)));
        let open = self.equalizer.presets;
        Popover::new("equalizer-presets-backdrop", button)
            .anchor(Corner::TopRight, point(PRESET_MENU_WIDTH, PRESET_MENU_TOP))
            .when(open.is_visible(cx), |this| {
                this.menu(self.preset_menu(picked, theme, cx), open)
            })
            .on_dismiss(cx.listener(|this, _, _, cx| this.open_presets(false, cx)))
    }

    /// All presets, `picked` checked, and what saves the bands as one or
    /// deletes the one picked, if it's the user's.
    fn preset_menu(&self, picked: Option<Preset>, theme: &Theme, cx: &mut Context<Self>) -> Panel {
        let picked_name = picked.as_ref().map(|preset| preset.name.clone());
        let presets = equalizer::presets(&cx.global::<Settings>().equalizer_presets);
        let rows = presets.into_iter().map(|Preset { name, .. }| {
            let id = SharedString::from(format!("equalizer-preset-{name}"));
            MenuRow::new(id, name.clone())
                .small()
                .checked(picked_name.as_deref() == Some(name.as_str()))
                .mx_1()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_presets(false, cx);
                    this.send(
                        "block.audio.equalizer.set_preset",
                        json!({ "preset": name }),
                        cx,
                    );
                }))
        });
        let rows: Vec<_> = rows.collect();
        let save = MenuRow::new("equalizer-save-preset", "Save as Preset…")
            .small()
            .mx_1()
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_presets(false, cx);
                this.ask_preset_name(window, cx);
            }));
        let delete = picked.filter(|preset| preset.own).map(|preset| {
            MenuRow::new(
                "equalizer-delete-preset",
                format!("Delete “{}”", preset.name),
            )
            .small()
            .mx_1()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_presets(false, cx);
                let delete = Invocation::new("app.equalizer.delete_preset")
                    .with_args(json!({ "preset": preset.name }));
                api::dispatch(delete, cx);
            }))
        });
        Panel::menu()
            .w(PRESET_MENU_WIDTH)
            .child(
                div()
                    .id("equalizer-presets")
                    .max_h(menu::MAX_HEIGHT)
                    .overflow_y_scroll()
                    .py(menu::PADDING)
                    .children(rows),
            )
            .child(
                div()
                    .border_t_1()
                    .border_color(theme.border)
                    .py(menu::PADDING)
                    .child(save)
                    .children(delete),
            )
    }

    fn open_presets(&mut self, open: bool, cx: &mut Context<Self>) {
        self.equalizer.presets.set_open(open, cx);
        cx.notify();
    }

    /// A slider for each of `bands`, with its gain.
    fn bands(
        &self,
        bands: Bands,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let sliders = (0..BANDS).map(|index| {
            let gain = bands.gains()[index];
            let position = (gain / MAX_BAND_GAIN + 1.) / 2.;
            let drag = Rc::clone(&self.equalizer.drags[index]);
            let id = SharedString::from(format!("equalizer-band-{}", BAND_HERTZ[index]));
            let slider = Slider::new(id, position, drag)
                .small()
                .zero(0.5)
                .notches(vec![0.5])
                .snap(vec![0.5], BAND_SNAP)
                .on_change(cx.listener(move |this, event: &SliderEvent, _, cx| {
                    let gain = (event.value * 2. - 1.) * MAX_BAND_GAIN;
                    let gain = (gain / STEP).round() * STEP;
                    this.send(
                        "block.audio.equalizer.set_band",
                        json!({ "band": BAND_HERTZ[index], "gain": gain }),
                        cx,
                    );
                }));
            let text = |text: SharedString| {
                (div().flex_none().text_xs())
                    .text_color(theme.text_muted)
                    .child(text)
            };
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(text(BAND_NAMES[index].into()).w(BAND_LABEL_WIDTH))
                .child(div().flex_1().child(slider))
                .child(
                    text(gain_label(gain).into())
                        .w(BAND_GAIN_WIDTH)
                        .font_family(FONT)
                        .text_right(),
                )
        });
        div()
            .debug_selector(|| "equalizer-bands".into())
            .flex()
            .flex_col()
            .gap_1()
            .px_3()
            .py_2p5()
            .children(sliders)
    }

    /// Ask what to call the preset that the bands are saved as.
    fn ask_preset_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = (self.equalizer.naming.as_ref()).map(|(sheet, _)| sheet.read(cx).sheet());
        let sheet = cx.new(|cx| {
            NameSheet::new("save-preset", "Save Preset", None, before, window, cx).saves(cx)
        });
        let events = cx.subscribe_in(&sheet, window, |this, sheet, event, window, cx| {
            if let NameEvent::Name(name) = event {
                match equalizer::own_name(name) {
                    Ok(name) => this.send(
                        "block.audio.equalizer.save_preset",
                        json!({ "name": name }),
                        cx,
                    ),
                    Err(why) => {
                        sheet.update(cx, |sheet, cx| sheet.show_error(format!("{why}."), cx));
                        return;
                    }
                }
            }
            sheet.update(cx, |sheet, cx| sheet.close(cx));
            window.blur();
            cx.notify();
        });
        self.equalizer.naming = Some((sheet, events));
        cx.notify();
    }

    /// The sheet over the window, while one is up.
    pub(super) fn name_sheet(&mut self, cx: &App) -> Option<impl IntoElement + use<>> {
        let naming = &mut self.equalizer.naming;
        naming.take_if(|(sheet, _)| sheet.read(cx).sheet().is_gone(cx));
        naming.as_ref().map(|(sheet, _)| {
            AnyView::from(sheet.clone()).cached(
                StyleRefinement::default()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            )
        })
    }
}

#[cfg(test)]
#[path = "tests/equalizer_view.rs"]
mod tests;
