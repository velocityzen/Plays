//! Command Line: whether a command line, `plays` and scripts, may run
//! commands and hear what changes, which is off until turned on here, and
//! why this Plays doesn't answer it, if it doesn't; and, on macOS,
//! installing `plays` where a terminal finds it.

use gpui::prelude::*;
use gpui::{AnyElement, Context, Window, div};

use super::form::{group, row, row_for, set};
use super::{Pane, SettingsView};
use crate::api::socket::NotListening;
use crate::api::{self, Invocation};
use crate::settings::Settings;
use crate::settings::fields::setting;
use crate::ui::components::{Button, Switch};
use crate::ui::theme::Theme;
use crate::ui::theme::settings::COMMAND_LINE_COLOR;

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
    ) -> Vec<AnyElement> {
        let mut rows = vec![row_for(
            &setting::COMMAND_LINE_CONTROL,
            Some(
                "Lets plays in a terminal, and scripts, run any command, list the \
                 windows and blocks, and hear what changes. Any program of yours \
                 can then, opening what Plays may, as files privacy settings keep \
                 from it. plays FILE opens files either way."
                    .into(),
            ),
            Switch::new("command-line-control", s.command_line_control)
                .on_toggle(|&on, _, cx| set(&setting::COMMAND_LINE_CONTROL, on, cx)),
        )];
        if let Some(why) = cx
            .try_global::<NotListening>()
            .and_then(|not| not.0.clone())
        {
            let hint = format!("{why} Turn control off and on to try again.");
            rows.push(
                div()
                    .debug_selector(|| "command-line-not-listening".into())
                    .child(row(
                        "Plays doesn't answer the command line",
                        Some(hint.into()),
                        div(),
                    ))
                    .into_any_element(),
            );
        }
        // Elsewhere, Plays is installed where the system keeps programs.
        if api::find("cli.install").is_some_and(|spec| (spec.available)()) {
            rows.push(row(
                "Command line tool",
                Some("Links plays into /usr/local/bin, where a terminal finds it.".into()),
                Button::new("install-cli", "Install")
                    .on_click(|_, _, cx| api::dispatch(Invocation::new("cli.install"), cx)),
            ));
        }
        vec![group(None, rows)]
    }
}
