//! The Command Line pane.
//!
//! It turns control from the command line on and off, and shows a problem if
//! the app cannot answer. On macOS, it also installs the command `plays` for
//! the terminal.

use gpui::prelude::*;
use gpui::{Context, Window, div};

use super::form::{Group, group, row, row_for, set};
use super::{Pane, SettingsView};
use crate::api::socket::NotListening;
use crate::api::{self, Invocation};
use crate::settings::Settings;
use crate::settings::fields::setting;
use ui::components::{Button, Switch};
use ui::theme::Theme;
use ui::theme::settings::COMMAND_LINE_COLOR;

/// What the switch allows.
const HINT: &str = if cfg!(target_os = "macos") {
    "Lets scripts, Shortcuts, and plays in a terminal, run any command"
} else {
    "Lets scripts, and plays in a terminal, run any command"
};

pub(super) struct CommandLinePane;

impl Pane for CommandLinePane {
    fn name(&self) -> &'static str {
        "Command Line"
    }

    fn icon(&self) -> &'static str {
        "terminal"
    }

    fn color(&self) -> u32 {
        COMMAND_LINE_COLOR
    }

    fn content(
        &self,
        _: &mut SettingsView,
        s: &Settings,
        _: &Theme,
        _: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Vec<Group> {
        let mut rows = vec![row_for(
            &setting::COMMAND_LINE_CONTROL,
            Some(HINT.into()),
            Switch::new("command-line-control", s.command_line_control)
                .on_toggle(|&on, _, cx| set(&setting::COMMAND_LINE_CONTROL, on, cx)),
        )];
        if let Some(why) = cx
            .try_global::<NotListening>()
            .and_then(|not| not.0.clone())
        {
            let hint = format!("{why} Turn control off and on to try again.");
            rows.push(
                row(
                    "Plays doesn't answer the command line",
                    Some(hint.into()),
                    div(),
                )
                .wrapped(|row| {
                    div()
                        .debug_selector(|| "command-line-not-listening".into())
                        .child(row)
                        .into_any_element()
                }),
            );
        }
        // Elsewhere, Plays is installed where the system keeps programs.
        if api::find("cli.install").is_some() {
            rows.push(row(
                "Command line tool",
                Some("Links plays into /usr/local/bin".into()),
                Button::new("install-cli", "Install")
                    .on_click(|_, _, cx| api::dispatch(Invocation::new("cli.install"), cx)),
            ));
        }
        vec![group(None, rows)]
    }
}
