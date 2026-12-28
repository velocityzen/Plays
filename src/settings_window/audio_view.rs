//! The Audio pane: the volume, the audio output, the speakers of each screen,
//! and the preferred languages for sound.

use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, Context, Corner, SharedString, Window, div, point};

use super::form::{Group, Row, group, range_slider, row, row_for, select_of, set};
use super::languages::List;
use super::languages_view::languages_group;
use super::{Pane, SettingsView};
use crate::api::commands::output;
use crate::audio::outputs::{self, SYSTEM_DEFAULT};
use crate::audio::{AudioEngine, Route};
use crate::equalizer;
use crate::player_window::screen_speakers;
use crate::screens;
use crate::settings::fields::setting;
use crate::settings::{AudioDevice, MAX_VOLUME_RANGE, ScreenSpeakers, Settings, fields};
use ui::components::{Button, MenuRow, Panel, Popover, Segmented, Switch};
use ui::theme::Theme;
use ui::theme::menu;
use ui::theme::settings::{
    AUDIO_COLOR, DEVICE_BUTTON_WIDTH, DEVICE_MENU_WIDTH, MENU_TOP, OUTPUT_MAX_WIDTH,
};

pub(super) struct AudioPane;

impl Pane for AudioPane {
    fn name(&self) -> &'static str {
        "Audio"
    }

    fn icon(&self) -> &'static str {
        "volume"
    }

    fn color(&self) -> u32 {
        AUDIO_COLOR
    }

    fn content(
        &self,
        view: &mut SettingsView,
        s: &Settings,
        theme: &Theme,
        _: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Vec<Group> {
        let screens = std::iter::once(row_for(
            &setting::SOUND_FOLLOWS_SCREEN,
            None,
            Switch::new("sound-follows-screen", s.sound_follows_screen)
                .on_toggle(|&on, _, cx| set(&setting::SOUND_FOLLOWS_SCREEN, on, cx)),
        ))
        .chain(screen_rows(s, cx))
        .collect();
        vec![
            group(Some("Volume"), volume_rows(view, s, cx)),
            group(Some("Output"), output_rows(view, s, theme, cx)),
            group(Some("Screens"), screens),
            languages_group(view, List::Audio, s, theme, cx),
        ]
    }

    fn leave(&self, view: &mut SettingsView) {
        view.language_menu = None;
    }
}

/// The volume of everything, and what files open with.
fn volume_rows(view: &mut SettingsView, s: &Settings, cx: &mut Context<SettingsView>) -> Vec<Row> {
    let presets = equalizer::presets(&s.equalizer_presets).into_iter();
    let presets = presets.map(|preset| (Some(preset.name.clone()), preset.name.into()));
    let presets = std::iter::once((None, "Off".into())).chain(presets);
    vec![
        row_for(
            &setting::MAX_VOLUME,
            Some("Each volume slider goes up to this. Above 100% is louder than the file".into()),
            range_slider(
                view,
                "max-volume",
                &setting::MAX_VOLUME,
                s.max_volume(),
                MAX_VOLUME_RANGE,
                20.0,
            ),
        )
        .found_by(["master", "louder", "200%"]),
        row_for(
            &setting::DEFAULT_VOLUME,
            None,
            range_slider(
                view,
                "default-volume",
                &setting::DEFAULT_VOLUME,
                s.default_volume(),
                0.0..=s.max_volume(),
                100.0,
            ),
        ),
        row_for(
            &setting::SAME_LOUDNESS,
            Some("Loud and quiet files sound equally loud".into()),
            Switch::new("same-loudness", s.same_loudness)
                .on_toggle(|&on, _, cx| set(&setting::SAME_LOUDNESS, on, cx)),
        )
        .found_by(["replaygain", "r128", "lufs", "normalize"]),
        row_for(
            &setting::EQUALIZER,
            None,
            select_of(
                view,
                "equalizer",
                &setting::EQUALIZER,
                presets.collect(),
                &s.equalizer,
                cx,
            ),
        )
        .found_by(["eq", "bass", "treble", "preset"]),
    ]
}

/// The output picked, whether Plays waits for it, and the one it plays
/// through now.
fn output_rows(
    view: &SettingsView,
    s: &Settings,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> Vec<Row> {
    let output = &s.audio_output;
    let picker = row_for(
        &setting::AUDIO_OUTPUT_DEVICE,
        None,
        device_picker(view, s, theme, cx),
    );
    let wait = output.device.as_ref().map(|device| {
        row_for(
            &setting::AUDIO_OUTPUT_WAIT_FOR_DEVICE,
            Some(format!("Nothing plays while {} isn't connected", device.name).into()),
            Switch::new("wait-for-device", output.wait_for_device)
                .on_toggle(|&on, _, cx| set(&setting::AUDIO_OUTPUT_WAIT_FOR_DEVICE, on, cx)),
        )
    });
    let standing_in = match AudioEngine::route(cx) {
        Some(Route::Device {
            missing: Some(name),
            ..
        }) => Some(format!("Until {name} is connected").into()),
        _ => None,
    };
    let through = row(
        "Playing through",
        standing_in,
        div()
            .text_sm()
            .text_color(theme.text_muted)
            .max_w(OUTPUT_MAX_WIDTH)
            .truncate()
            .child(AudioEngine::device_description(cx)),
    );
    [picker].into_iter().chain(wait).chain([through]).collect()
}

/// A row for each screen connected, and each one set otherwise that
/// isn't, picking what a window moved there does with its sound; Same as
/// the App, picked as it plays through a screen's speakers, picks Never.
fn screen_rows(s: &Settings, cx: &App) -> Vec<Row> {
    let mut listed: Vec<(String, String)> = Vec::new();
    for screen in screens::connected(cx) {
        if listed.iter().any(|(name, _)| *name == screen.name) {
            continue;
        }
        let hint = match screen_speakers(&screen, cx) {
            Some(speakers) => format!("Its speakers: {speakers}"),
            None => "No speakers of its own".to_owned(),
        };
        listed.push((screen.name, hint));
    }
    for (name, &choice) in &s.screen_speakers {
        if choice != ScreenSpeakers::Default && !listed.iter().any(|(listed, _)| listed == name) {
            listed.push((name.clone(), "Not connected".to_owned()));
        }
    }
    listed
        .into_iter()
        .enumerate()
        .map(|(ix, (name, hint))| {
            let picked = s.speakers_of_screen(&name);
            let choices = s.screen_speakers.clone();
            let screen = name.clone();
            let pick = Segmented::new(("screen-speakers", ix), &fields::SCREEN_SPEAKERS, picked)
                .on_select(move |&choice, _, cx| {
                    let mut choices = choices.clone();
                    if choice == ScreenSpeakers::Default {
                        choices.remove(&screen);
                    } else {
                        choices.insert(screen.clone(), choice);
                    }
                    set(&setting::SCREEN_SPEAKERS, choices, cx);
                });
            row(name, Some(hint.into()), pick)
        })
        .collect()
}

/// The button that shows the output picked and opens the menu of them.
fn device_picker(
    view: &SettingsView,
    s: &Settings,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let name = s.audio_output.device.as_ref().map_or_else(
        || SharedString::from(SYSTEM_DEFAULT),
        |d| d.name.clone().into(),
    );
    Popover::new(
        "devices-backdrop",
        Button::new("audio-device", name)
            .icon_right("chevron-up-down")
            .w(DEVICE_BUTTON_WIDTH)
            .on_click(cx.listener(open_devices)),
    )
    .anchor(Corner::TopRight, point(DEVICE_BUTTON_WIDTH, MENU_TOP))
    .when(view.device_menu.is_visible(cx), |this| {
        this.menu(device_menu(s, theme, cx), view.device_menu)
    })
    .on_dismiss(cx.listener(|view, _, _, cx| {
        view.device_menu.set_open(false, cx);
        cx.notify();
    }))
    .into_any_element()
}

/// System Default, every output connected, and the one picked if it
/// isn't.
fn device_menu(s: &Settings, theme: &Theme, cx: &mut Context<SettingsView>) -> impl IntoElement {
    let picked = s.audio_output.device.as_ref();
    let mut choices: Vec<(Option<AudioDevice>, bool, Option<&'static str>)> =
        vec![(None, picked.is_none(), None)];
    choices.extend(
        outputs::outputs(AudioEngine::devices(cx), picked, None)
            .into_iter()
            .map(|listed| {
                let note = listed.note();
                (Some(listed.device), listed.checked, note)
            }),
    );
    let rows = choices
        .into_iter()
        .enumerate()
        .map(|(ix, (device, checked, detail))| {
            let label = device.as_ref().map_or_else(
                || SharedString::from(SYSTEM_DEFAULT),
                |d| d.name.clone().into(),
            );
            MenuRow::new(ix, label)
                .checked(checked)
                .when_some(detail, |this, detail| {
                    this.detail(div().text_color(theme.text_muted).child(detail))
                })
                .mx_1()
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.device_menu.set_open(false, cx);
                    // As the Audio menu picks it.
                    window.dispatch_action(Box::new(output::set_device(device.as_ref())), cx);
                    cx.notify();
                }))
        })
        .collect::<Vec<_>>();
    Panel::menu()
        .w(DEVICE_MENU_WIDTH)
        .max_h(menu::MAX_HEIGHT)
        .scrollable()
        .py(menu::PADDING)
        .children(rows)
}

fn open_devices(
    view: &mut SettingsView,
    _: &ClickEvent,
    _: &mut Window,
    cx: &mut Context<SettingsView>,
) {
    // Outputs come and go: list them again, and show them as they were
    // meanwhile.
    AudioEngine::list_devices(cx);
    view.device_menu.set_open(true, cx);
    cx.notify();
}

#[cfg(test)]
#[path = "tests/audio_view.rs"]
mod tests;
