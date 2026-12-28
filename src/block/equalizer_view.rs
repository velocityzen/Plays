//! The controls of an equalizer: a switch, the presets, and a fader for each
//! band.
//!
//! The view is the same for the equalizer of a block, in its equalizer window,
//! and for the one of all blocks, in Settings ([`Edits`]). A change is heard at
//! once, also while the user drags a fader. A double click on a fader sets its
//! band to zero. The user can also save the bands as a preset, load a preset
//! from a file, delete a preset, and add the default presets again. All changes
//! are commands or settings.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, AnyView, App, Context, Corner, Entity, FocusHandle, PathPromptOptions, Pixels,
    PromptLevel, SharedString, StyleRefinement, Subscription, WeakEntity, Window, div, point,
};
use serde_json::{Value, json};

use super::Block;
use crate::api::commands::equalizer::BAND_HERTZ;
use crate::api::{self, Error, Invocation};
use crate::equalizer::{BlockEqualizer, Preset, Presets, gain_label, valid_name};
use crate::settings::fields::setting;
use crate::settings::{Save, Settings};
use media::{BANDS, Bands, Equalizer, MAX_BAND_GAIN};
use ui::components::name_sheet::{NameEvent, NameSheet};
use ui::components::{
    Button, ButtonVariant, ComponentSize, Fader, FormRow, MenuFade, MenuRow, Panel, Popover, Slide,
    SliderEvent, Switch,
};
use ui::frame;
use ui::theme::Theme;
use ui::theme::controls::{DISABLED, FADER_HEIGHT, SLIDER_KNOB};
use ui::theme::equalizer::{BAND_SNAP, PRESET_MENU_WIDTH, SCALE_LINE, SCALE_WIDTH, TOP};
use ui::theme::layout::TOOLBAR_HEIGHT;
use ui::theme::menu;
use ui::theme::settings::MENU_TOP;

/// What the menu of the presets calls the equalizer in Settings.
const AS_IN_SETTINGS: &str = "As in Settings";

/// How finely a fader sets a band, in decibels.
const STEP: f32 = 0.5;

/// What each band is called under its fader, from the lowest to the highest.
const SHORT_NAMES: [&str; BANDS] = [
    "31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k",
];

/// The equalizer that an [`EqualizerView`] shows and changes.
pub enum Edits {
    /// The equalizer of a block.
    Block(WeakEntity<Block>),
    /// The equalizer in Settings, for all blocks without one of their own.
    Settings,
}

impl Edits {
    /// How its buttons look: see-through in the window of a block, as that has
    /// the background of the block.
    fn button(&self) -> ButtonVariant {
        match self {
            Self::Block(_) => ButtonVariant::Clear,
            Self::Settings => ButtonVariant::Normal,
        }
    }
}

/// The view with the controls of an equalizer.
///
/// Its owner also draws [`name_sheet`](Self::name_sheet) over the window.
pub struct EqualizerView {
    edits: Edits,
    /// Whether the fader of each band is being dragged.
    drags: [Rc<Cell<bool>>; BANDS],
    presets: MenuFade,
    /// The preset that was picked or saved last, whose name a new one starts
    /// with.
    last: Option<String>,
    naming: Option<Naming>,
    /// Draws it again as the presets change. As its block changes, gpui does.
    _changes: Subscription,
}

/// Whether a block has the equalizer that is on in Settings, or its own.
#[derive(Clone, Copy, PartialEq)]
enum Follows {
    Yes,
    No,
}

/// The sheet that asks what to call a new preset.
struct Naming {
    sheet: Entity<NameSheet>,
    /// What the keys go back to once it closes.
    back: Option<FocusHandle>,
    _events: Subscription,
}

impl EqualizerView {
    /// Creates the view, and reads the files of the presets again.
    pub fn new(edits: Edits, cx: &mut Context<Self>) -> Self {
        Presets::refresh(cx);
        Self {
            edits,
            drags: Default::default(),
            presets: MenuFade::default(),
            last: None,
            naming: None,
            _changes: cx.observe_global::<Presets>(|_, cx| cx.notify()),
        }
    }

    /// The equalizer, and whether there's sound for it; `None` once its block
    /// is gone.
    fn equalizer(&self, cx: &App) -> Option<(Equalizer, bool)> {
        match &self.edits {
            Edits::Block(block) => {
                let block = block.upgrade()?;
                let block = block.read(cx);
                Some((block.effects().equalizer, block.player().has_audio()))
            }
            Edits::Settings => Some((cx.global::<Settings>().equalizer, true)),
        }
    }

    /// How its block has the equalizer in Settings, if that is on: `None` for
    /// the one in Settings itself.
    fn follows_settings(&self, cx: &App) -> Option<Follows> {
        let Edits::Block(block) = &self.edits else {
            return None;
        };
        if !cx.global::<Settings>().equalizer.on {
            return None;
        }
        let equalizer = block.upgrade()?.read(cx).equalizer();
        Some(match equalizer {
            BlockEqualizer::AsInSettings { .. } => Follows::Yes,
            BlockEqualizer::On { .. } | BlockEqualizer::Off { .. } => Follows::No,
        })
    }

    /// `command` with `args`, on its block if it has one.
    fn on_block(&self, command: &str, args: Value, cx: &App) -> Option<Invocation> {
        let Edits::Block(block) = &self.edits else {
            return None;
        };
        let id = block.upgrade()?.read(cx).id();
        let invocation = Invocation::new(command).with_args(args);
        Some(invocation.on_block(id.to_string()))
    }

    fn turn(&self, on: bool, cx: &mut Context<Self>) {
        match self.edits {
            Edits::Block(_) => {
                let command = if on {
                    "block.audio.equalizer.on"
                } else {
                    "block.audio.equalizer.off"
                };
                if let Some(turn) = self.on_block(command, Value::Null, cx) {
                    api::dispatch(turn, cx);
                }
            }
            Edits::Settings => set_setting(&setting::EQUALIZER_ON, json!(on), cx),
        }
    }

    /// Set the band at `index` to `gain`, as its fader is dragged there.
    fn set_band(&self, index: usize, gain: f32, slide: Slide, cx: &mut Context<Self>) {
        match self.edits {
            Edits::Block(_) => {
                let args = json!({ "band": BAND_HERTZ[index], "gain": gain });
                if let Some(set) = self.on_block("block.audio.equalizer.set_band", args, cx) {
                    api::dispatch(set, cx);
                }
            }
            Edits::Settings => {
                let bands = cx.global::<Settings>().equalizer.bands;
                let bands = bands.with_gain(index, gain);
                if slide == Slide::End {
                    set_for_all(bands, cx);
                } else {
                    // Heard and shown, but only saved once it's let go.
                    Settings::update(cx, Save::Later, |settings| {
                        settings.equalizer = Equalizer { on: true, bands };
                    });
                }
            }
        }
    }

    /// Set the bands as the preset `name` says.
    fn pick(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(preset) = Presets::of(cx).named(name) else {
            return;
        };
        self.last = Some(preset.name.clone());
        match self.edits {
            Edits::Block(_) => {
                let args = json!({ "preset": preset.name });
                if let Some(set) = self.on_block("block.audio.equalizer.set_preset", args, cx) {
                    api::dispatch(set, cx);
                }
            }
            Edits::Settings => set_for_all(preset.bands, cx),
        }
        cx.notify();
    }

    /// The preset with these `bands`: the one picked last, if several have them.
    fn picked(&self, bands: Bands, cx: &App) -> Option<Preset> {
        let presets = Presets::of(cx);
        let last = self.last.as_deref().and_then(|name| presets.named(name));
        last.filter(|preset| preset.bands == bands)
            .or_else(|| presets.with_bands(bands))
    }

    /// The presets: the button that shows the one with these `bands` and opens
    /// the menu of all, and the buttons that save and load one.
    fn preset_row(
        &self,
        bands: Bands,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let follows = self.follows_settings(cx);
        let picked = match follows {
            Some(Follows::Yes) => None,
            _ => self.picked(bands, cx),
        };
        let name = match (follows, &picked) {
            (Some(Follows::Yes), _) => AS_IN_SETTINGS,
            (_, Some(preset)) => preset.name.as_str(),
            (_, None) => "Custom",
        };
        let look = self.edits.button();
        let button = Button::new("equalizer-preset", name.to_owned())
            .variant(look)
            .icon_right("chevron-up-down")
            .w(PRESET_MENU_WIDTH)
            .on_click(cx.listener(|this, _, _, cx| {
                Presets::refresh(cx);
                this.open_presets(true, cx);
            }));
        let open = self.presets;
        let menu = Popover::new("equalizer-presets-backdrop", button)
            .anchor(Corner::TopLeft, point(Pixels::ZERO, MENU_TOP))
            .when(open.is_visible(cx), |this| {
                let menu = self.preset_menu(picked, follows, theme, cx);
                this.menu(menu.max_h(menu_room(window)), open)
            })
            .on_dismiss(cx.listener(|this, _, _, cx| this.open_presets(false, cx)));
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .pb_2()
            .child(menu)
            .child(div().flex_1())
            .child(
                Button::new("equalizer-save-preset", "Save…")
                    .variant(look)
                    .tooltip("Save the bands as a preset")
                    .on_click(cx.listener(|this, _, window, cx| this.ask_name(window, cx))),
            )
            .child(
                Button::new("equalizer-load-preset", "Load…")
                    .variant(look)
                    .tooltip("Load an Equalizer APO, .eqf, .feq or EasyEffects file")
                    .on_click(cx.listener(|_, _, window, cx| ask_for_file(window, cx))),
            )
    }

    /// All presets, `picked` checked, and what deletes it, shows the files, or
    /// adds the default presets if some are missing. Before them, for a block,
    /// the equalizer in Settings while it's on, checked if the block `follows`
    /// it.
    fn preset_menu(
        &self,
        picked: Option<Preset>,
        follows: Option<Follows>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Panel {
        let as_in_settings = follows.map(|follows| {
            MenuRow::new("equalizer-as-in-settings", AS_IN_SETTINGS)
                .checked(follows == Follows::Yes)
                .mx_1()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_presets(false, cx);
                    let command = "block.audio.equalizer.use_settings";
                    if let Some(follow) = this.on_block(command, Value::Null, cx) {
                        api::dispatch(follow, cx);
                    }
                }))
        });
        let picked_name = picked.as_ref().map(|preset| preset.name.clone());
        let presets = Presets::of(cx);
        let misses_defaults = presets.misses_defaults();
        let names: Vec<_> = presets.iter().map(|(name, _)| name.to_owned()).collect();
        let rows = names.into_iter().map(|name| {
            let id = SharedString::from(format!("equalizer-preset-{name}"));
            MenuRow::new(id, name.clone())
                .checked(picked_name.as_deref() == Some(name.as_str()))
                .mx_1()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_presets(false, cx);
                    this.pick(&name, cx);
                }))
        });
        let rows: Vec<_> = rows.collect();
        let delete = picked.map(|preset| {
            MenuRow::new(
                "equalizer-delete-preset",
                format!("Delete “{}”", preset.name),
            )
            .mx_1()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_presets(false, cx);
                let delete = Invocation::new("app.equalizer.delete_preset")
                    .with_args(json!({ "preset": preset.name }));
                run_then(delete, window, cx, warn_if_failed);
            }))
        });
        let reveal = MenuRow::new("equalizer-reveal-presets", "Show Preset Files")
            .mx_1()
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_presets(false, cx);
                api::dispatch(Invocation::new("app.equalizer.reveal_presets"), cx);
            }));
        let add_defaults =
            MenuRow::new("equalizer-add-default-presets", "Add Default Presets").mx_1();
        let add_defaults = if misses_defaults {
            add_defaults.on_click(cx.listener(|this, _, window, cx| {
                this.open_presets(false, cx);
                let add = Invocation::new("app.equalizer.add_default_presets");
                run_then(add, window, cx, warn_if_failed);
            }))
        } else {
            add_defaults.opacity(DISABLED)
        };
        Panel::menu()
            .w(PRESET_MENU_WIDTH)
            .flex()
            .flex_col()
            .child(
                div()
                    .id("equalizer-presets")
                    .debug_selector(|| "equalizer-presets".into())
                    .min_h_0()
                    .max_h(menu::MAX_HEIGHT)
                    .overflow_y_scroll()
                    .py(menu::PADDING)
                    .children(as_in_settings)
                    .children(rows),
            )
            .child(
                div()
                    .flex_none()
                    .border_t_1()
                    .border_color(theme.border)
                    .py(menu::PADDING)
                    .children(delete)
                    .child(reveal)
                    .child(add_defaults),
            )
    }

    fn open_presets(&mut self, open: bool, cx: &mut Context<Self>) {
        self.presets.set_open(open, cx);
        cx.notify();
    }

    /// A fader for each of `bands`, its gain over it and its name under it,
    /// beside the scale. All of them grow alike with the room there is, which
    /// in Settings is only what they need.
    fn bands(&self, bands: Bands, theme: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let line = |text: SharedString| {
            let line = div().h(SCALE_LINE).line_height(SCALE_LINE).text_xs();
            line.whitespace_nowrap().child(text)
        };
        let faders = (0..BANDS).map(|index| {
            let gain = bands.gains()[index];
            let position = (gain / MAX_BAND_GAIN + 1.) / 2.;
            let id = SharedString::from(format!("equalizer-band-{}", BAND_HERTZ[index]));
            let fader = Fader::new(id, position, Rc::clone(&self.drags[index]))
                .snap(BAND_SNAP)
                .grow()
                .on_change(cx.listener(move |this, event: &SliderEvent, _, cx| {
                    let gain = (event.value * 2. - 1.) * MAX_BAND_GAIN;
                    let gain = (gain / STEP).round() * STEP;
                    this.set_band(index, gain, event.slide, cx);
                }));
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .child(line(number(gain)))
                .child(fader)
                .child(line(SHORT_NAMES[index].into()).text_color(theme.text_muted))
        });
        // Each line of the scale is beside where a knob is with that gain, the
        // outer ones a little past the ends of the faders.
        let size = ComponentSize::default();
        let beside = (SCALE_LINE - size.pick(SLIDER_KNOB)) / 2.;
        let scale = [MAX_BAND_GAIN, 0., -MAX_BAND_GAIN].map(|gain| line(number(gain)));
        let scale = div()
            .flex_none()
            .w(SCALE_WIDTH)
            .flex()
            .flex_col()
            .gap_1()
            .text_color(theme.text_muted)
            .items_end()
            .child(line("dB".into()))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .flex_grow()
                    .w_full()
                    .h(size.pick(FADER_HEIGHT))
                    .child(
                        div()
                            .absolute()
                            .top(-beside)
                            .bottom(-beside)
                            .right_0()
                            .flex()
                            .flex_col()
                            .justify_between()
                            .items_end()
                            .children(scale),
                    ),
            )
            .child(line("Hz".into()));
        div()
            .debug_selector(|| "equalizer-bands".into())
            .flex_none()
            .flex_grow()
            .flex()
            .px_3()
            .pb_3()
            .child(scale)
            .children(faders)
    }

    /// Ask what to call the preset that the bands are saved as.
    fn ask_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = (self.naming.as_ref()).map(|naming| naming.sheet.read(cx).sheet());
        let back = window.focused(cx);
        let last = self.last.clone();
        let sheet = cx.new(|cx| {
            let name = last.as_deref();
            NameSheet::new("save-preset", "Save Preset", name, before, window, cx).saves(cx)
        });
        let events = cx.subscribe_in(&sheet, window, |this, sheet, event, window, cx| {
            match event {
                NameEvent::Name(name) => this.save(name, sheet, window, cx),
                NameEvent::Dismiss => this.close_sheet(window, cx),
            }
            cx.notify();
        });
        self.naming = Some(Naming {
            sheet,
            back,
            _events: events,
        });
        cx.notify();
    }

    /// Close the sheet that asks for a name, the keys going back to what had
    /// them.
    fn close_sheet(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(naming) = &self.naming else {
            return;
        };
        naming.sheet.update(cx, |sheet, cx| sheet.close(cx));
        match &naming.back {
            Some(back) => window.focus(back),
            None => window.blur(),
        }
        cx.notify();
    }

    /// Save the bands as the preset `name`, and close the `sheet` that asked
    /// for it, or have it say why not.
    fn save(
        &self,
        name: &str,
        sheet: &Entity<NameSheet>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = match valid_name(name) {
            Ok(name) => name,
            Err(why) => {
                sheet.update(cx, |sheet, cx| sheet.show_error(format!("{why}."), cx));
                return;
            }
        };
        let args = json!({ "name": name });
        let save = match self.edits {
            Edits::Block(_) => self.on_block("block.audio.equalizer.save_preset", args, cx),
            Edits::Settings => Some(Invocation::new("app.equalizer.save_preset").with_args(args)),
        };
        let Some(save) = save else {
            return;
        };
        let sheet = sheet.clone();
        run_then(save, window, cx, move |this, done, window, cx| match done {
            Ok(_) => {
                this.last = Some(name);
                this.close_sheet(window, cx);
            }
            Err(err) => sheet.update(cx, |sheet, cx| sheet.show_error(err.to_string(), cx)),
        });
    }

    /// Returns the sheet that asks for the name of a new preset, while it is
    /// open. Draw it over all other content of the window.
    pub fn name_sheet(&mut self, cx: &App) -> Option<impl IntoElement + use<>> {
        let naming = &mut self.naming;
        naming.take_if(|naming| naming.sheet.read(cx).sheet().is_gone(cx));
        naming.as_ref().map(|naming| {
            AnyView::from(naming.sheet.clone()).cached(
                StyleRefinement::default()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            )
        })
    }
}

/// The height that the menu of the presets has in `window`: it stays under the
/// title bar, whose buttons are over what the window draws.
fn menu_room(window: &Window) -> Pixels {
    let inside = frame::inside(window.viewport_size(), window.window_decorations());
    inside.height - TOP.max(TOOLBAR_HEIGHT) - menu::WINDOW_MARGIN
}

/// `gain` as its label has it, without the unit.
fn number(gain: f32) -> SharedString {
    gain_label(gain).replace(" dB", "").into()
}

/// Turn the equalizer in Settings on, with these `bands`.
fn set_for_all(bands: Bands, cx: &mut App) {
    set_setting(&setting::EQUALIZER_BANDS, json!(bands), cx);
    if !cx.global::<Settings>().equalizer.on {
        set_setting(&setting::EQUALIZER_ON, json!(true), cx);
    }
}

/// Set `field` as every control in Settings does.
fn set_setting(field: &crate::settings::fields::Field, value: Value, cx: &mut App) {
    let args = json!({"key": field.key, "value": value});
    api::dispatch(Invocation::new("app.settings.set").with_args(args), cx);
}

/// Ask for a file with a preset, add it to the presets, and pick it.
fn ask_for_file(window: &mut Window, cx: &mut Context<EqualizerView>) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Load".into()),
    });
    cx.spawn_in(window, async move |this, cx| {
        let path = paths.await.ok()?.ok()??.into_iter().next()?;
        this.update_in(cx, |_, window, cx| load(&path, window, cx))
            .ok()
    })
    .detach();
}

/// Add the preset in the file at `path` to the presets, and pick it.
fn load(path: &Path, window: &mut Window, cx: &mut Context<EqualizerView>) {
    let load = Invocation::new("app.equalizer.load_preset").with_args(json!({ "path": path }));
    run_then(load, window, cx, |this, done, window, cx| match done {
        Ok(name) => this.pick(name.as_str().unwrap_or_default(), cx),
        Err(err) => warn(&err.to_string(), window, cx),
    });
}

/// Run `command` once no window is held, and then `then` with its result.
fn run_then(
    command: Invocation,
    window: &mut Window,
    cx: &mut Context<EqualizerView>,
    then: impl FnOnce(
        &mut EqualizerView,
        Result<Value, Error>,
        &mut Window,
        &mut Context<EqualizerView>,
    ) + 'static,
) {
    let (window, view) = (window.window_handle(), cx.weak_entity());
    cx.defer(move |cx| {
        let done = api::run(command, cx);
        // The window can be gone, for example if its block was closed.
        let _ = window.update(cx, |_, window, cx| {
            view.update(cx, |view, cx| then(view, done, window, cx))
        });
    });
}

/// Say why what the menu of the presets ran wasn't `done`, if so.
fn warn_if_failed(
    _: &mut EqualizerView,
    done: Result<Value, Error>,
    window: &mut Window,
    cx: &mut Context<EqualizerView>,
) {
    if let Err(err) = done {
        warn(&err.to_string(), window, cx);
    }
}

/// Say in a dialog over `window` why a preset can't be loaded, deleted or
/// added.
fn warn(why: &str, window: &mut Window, cx: &mut App) {
    // Nothing to do with the answer: the one button closes it.
    drop(window.prompt(PromptLevel::Warning, why, None, &["OK"], cx));
}

impl Render for EqualizerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((Equalizer { on, bands }, has_sound)) = self.equalizer(cx) else {
            return div().into_any_element();
        };
        let theme = Theme::get(window, cx);
        let (label, hint) = match self.edits {
            Edits::Block(_) if !has_sound => ("Equalizer", Some("This file has no sound")),
            Edits::Block(_) => ("Equalizer", None),
            Edits::Settings => (
                setting::EQUALIZER_ON.title.as_ref(),
                Some("A block with its own equalizer does not use this one"),
            ),
        };
        let switch = Switch::new("equalizer", on)
            .disabled(!has_sound)
            .on_toggle(cx.listener(|this, &on: &bool, _, cx| this.turn(on, cx)));
        let faders: AnyElement = self
            .bands(bands, &theme, cx)
            .when(!on || !has_sound, |this| this.opacity(DISABLED))
            .into_any_element();
        div()
            .debug_selector(|| "equalizer-controls".into())
            .flex_none()
            .flex_grow()
            .flex()
            .flex_col()
            .child(FormRow::new(label.to_owned(), switch).hint(hint))
            .child(self.preset_row(bands, &theme, window, cx))
            .child(faders)
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "tests/equalizer_view.rs"]
mod tests;
