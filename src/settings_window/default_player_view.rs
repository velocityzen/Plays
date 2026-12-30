//! The Default Player pane.
//!
//! It shows each format that Plays supports, with the app that opens its files
//! now. The user selects the formats that Plays will open. macOS asks the user
//! to confirm each of them, so the app requests only the selected formats.

use file_types::{Format, Kind};
use gpui::{Context, SharedString, Window, div};

use super::default_player::State;
use super::form::{Group, Row, group, row};
use super::{Pane, SettingsView};
use crate::app::default_player::{Opener, System};
use crate::settings::Settings;
use ui::components::{Button, Switch};
use ui::theme::Theme;
use ui::theme::settings::DEFAULT_PLAYER_COLOR;

/// The name of the pane, at which the command opens Settings.
pub const NAME: &str = "Default Player";

pub(super) struct DefaultPlayerPane;

impl Pane for DefaultPlayerPane {
    fn name(&self) -> &'static str {
        NAME
    }

    fn icon(&self) -> &'static str {
        "file-play"
    }

    fn color(&self) -> u32 {
        DEFAULT_PLAYER_COLOR
    }

    fn content(
        &self,
        view: &mut SettingsView,
        _: &Settings,
        _: &Theme,
        _: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Vec<Group> {
        if view.default_player.start_reading() {
            read(cx);
        }
        let cant = (System::get(cx).unavailable_reason)();
        let state = &view.default_player;
        let mut groups = vec![group(None, vec![ask_row(state, cant.as_ref(), cx)])];
        match &state.openers {
            None => groups.push(group(None, vec![row("Looking…", None, div())])),
            Some(Err(why)) => groups.push(group(
                None,
                vec![row(
                    "Plays can't tell which app opens each format",
                    Some(why.clone().into()),
                    div(),
                )],
            )),
            Some(Ok(openers)) => {
                let locked = state.locked(cant.is_some());
                for (kind, title) in [(Kind::Video, "Video"), (Kind::Audio, "Audio")] {
                    let of_kind = State::of_kind(openers, kind);
                    let rows = kind_rows(kind, &of_kind, state, locked, cx);
                    groups.push(group(Some(title), rows));
                }
            }
        }
        groups
    }

    fn leave(&self, view: &mut SettingsView) {
        view.default_player.leave();
    }
}

/// The row that asks for Plays to open the formats picked, and says what
/// asking came to, or why it can't.
fn ask_row(state: &State, cant: Option<&String>, cx: &mut Context<SettingsView>) -> Row {
    let hint = state.hint(cant.map(String::as_str));
    let label = state.label();
    row(
        "Open files with Plays",
        Some(SharedString::from(hint)),
        Button::new("default-player-use", label)
            .disabled(!state.can_ask(cant.is_some()))
            .on_click(cx.listener(|view, _, _, cx| ask(view, cx))),
    )
}

/// A kind's rows: one that picks all its formats, then one a format.
fn kind_rows(
    kind: Kind,
    openers: &[&Opener],
    state: &State,
    locked: bool,
    cx: &mut Context<SettingsView>,
) -> Vec<Row> {
    let others = State::others(openers);
    let all = state.all_picked(&others);
    let all_id = format!("default-player-all-{}", kind.name());
    let label = format!("Every {} format", kind.name());
    let mut rows = vec![row(
        label,
        None,
        Switch::new(SharedString::from(all_id), all)
            .disabled(locked || others.is_empty())
            .on_toggle(cx.listener(move |view, &on: &bool, _, cx| {
                view.default_player.pick(&others, on);
                cx.notify();
            })),
    )];
    rows.extend(
        openers
            .iter()
            .map(|opener| format_row(opener, state, locked, cx)),
    );
    rows
}

/// A format's row: what it is, its extensions and its app now, and
/// whether it's picked for Plays, which it is for good once Plays opens it.
fn format_row(opener: &Opener, state: &State, locked: bool, cx: &mut Context<SettingsView>) -> Row {
    let format: &'static Format = opener.format;
    let extension = format.extension();
    let extensions: Vec<String> = format.extensions.iter().map(|e| format!(".{e}")).collect();
    let hint = format!("{} · {}", extensions.join(", "), opener.description());
    let on = state.is_on(opener);
    row(
        format.name,
        Some(hint.into()),
        Switch::new(
            SharedString::from(format!("default-player-{extension}")),
            on,
        )
        .disabled(locked || opener.plays)
        .on_toggle(cx.listener(move |view, &on: &bool, _, cx| {
            view.default_player.pick(&[extension], on);
            cx.notify();
        })),
    )
}

/// Read again which app opens each format, off the main thread, and have the
/// other parts of the system follow it, as the formats just changed or another
/// app may have changed them.
fn read(cx: &mut Context<SettingsView>) {
    let system = System::get(cx);
    (system.follow)(cx);
    let reading = (system.read)(cx);
    cx.spawn(async move |view, cx| {
        let openers = reading.await;
        view.update(cx, |view, cx| {
            view.default_player.read(openers);
            cx.notify();
        })
        .ok();
    })
    .detach();
}

/// Ask the system for Plays to open the formats picked; then say what came
/// of it, and read each format's app again.
fn ask(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let Some(formats) = view.default_player.ask() else {
        return;
    };
    let asking = (System::get(cx).make)(formats, cx);
    cx.spawn(async move |view, cx| {
        let made = asking.await;
        view.update(cx, |view, cx| {
            view.default_player.asked(&made);
            cx.notify();
        })
        .ok();
    })
    .detach();
    cx.notify();
}

#[cfg(test)]
#[path = "tests/default_player_view.rs"]
mod tests;
