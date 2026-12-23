//! Plays on Plays: letting other Plays cast here, the name they see, what
//! this one tells them it can do, and the senders paired with; then
//! looking for other Plays, those found, with what each can do, and those
//! paired with.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{Context, Entity, Focusable, KeyDownEvent, SharedString, Subscription, Window, div};

use super::form::{Group, Row, group, row, row_for, set};
use super::{Pane, SettingsView};
use crate::cast::{AppPlaysPairings, Casting, Looking, Protocol, computer, plays};
use crate::receiving::Receiving;
use crate::settings::Settings;
use crate::settings::fields::{self, setting};
use ui::components::{Button, Switch};
use ui::sentence::capitalized;
use ui::text_input::TextInput;
use ui::theme::Theme;
use ui::theme::settings::PLAYS_ON_PLAYS_COLOR;

pub(super) struct PlaysOnPlaysPane;

impl Pane for PlaysOnPlaysPane {
    fn name(&self) -> &'static str {
        "Plays on Plays"
    }

    fn icon(&self) -> &'static str {
        "playcast"
    }

    fn color(&self) -> u32 {
        PLAYS_ON_PLAYS_COLOR
    }

    fn content(
        &self,
        view: &mut SettingsView,
        s: &Settings,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Vec<Group> {
        let receive = row_for(
            &setting::CASTING_RECEIVE,
            Some(receive_hint().into()),
            div().debug_selector(|| "plays-receive".into()).child(
                Switch::new("plays-receive", s.casting.receive)
                    .on_toggle(|&on, _, cx| set(&setting::CASTING_RECEIVE, on, cx)),
            ),
        )
        .found_by(cfg!(target_os = "macos").then_some("firewall"))
        .wrapped(|row| {
            div()
                .debug_selector(|| "plays-receive-row".into())
                .child(row)
                .into_any_element()
        });
        let name = row_for(
            &setting::CASTING_RECEIVE_NAME,
            Some("What other Plays call this one; empty, this computer's name.".into()),
            div()
                .debug_selector(|| "plays-receive-name".into())
                .w_48()
                .child(name_field(view, s, window, cx)),
        );
        let told = match (Receiving::told(cx), Receiving::failed(cx)) {
            (Some(told), _) => plays::said(&told),
            (None, Some(why)) => format!(
                "Other Plays can't cast here, because {why}. To try again, turn that off and on."
            ),
            (None, None) => "Told once other Plays can cast here.".to_owned(),
        };
        let told = row("This Plays:", Some(told.into()), div()).wrapped(|row| {
            div()
                .debug_selector(|| "plays-told".into())
                .child(row)
                .into_any_element()
        });
        let mut this = vec![receive, name, told];
        this.extend(senders(cx));
        let mut others = vec![looking(s, cx)];
        others.extend(found(s, theme, cx));
        others.extend(paired(cx));
        vec![
            group(Some("This Plays"), this),
            group(Some("Other Plays"), others),
        ]
    }

    /// Return takes the name typed.
    fn key_down(
        &self,
        view: &mut SettingsView,
        event: &KeyDownEvent,
        cx: &mut Context<SettingsView>,
    ) {
        if event.keystroke.key == "enter" {
            take_name(view, cx);
        }
    }
}

/// What letting other Plays cast here does; on macOS, with what the
/// firewall asks the first time.
fn receive_hint() -> String {
    let hint = "Other Plays on this network find this one and cast to it, each in a window \
                of its own named after it. The first cast from each asks for the PIN this one \
                shows.";
    if cfg!(target_os = "macos") {
        format!(
            "{hint} The first time, macOS asks whether Plays may accept incoming \
             connections: Allow, or other Plays can't cast here."
        )
    } else {
        hint.to_owned()
    }
}

/// The field the name is typed in, while the pane shows: what it takes,
/// once Return is pressed or it loses the keys.
pub(super) struct NameField {
    input: Entity<TextInput>,
    /// The name Settings had when it last showed it.
    shown: Option<String>,
    _blurred: Subscription,
}

/// The name's field, made the first time the pane shows, showing the name
/// Settings have as it changes: not what's typed, while it's typed.
fn name_field(
    view: &mut SettingsView,
    s: &Settings,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) -> Entity<TextInput> {
    let field = view.receive_name.get_or_insert_with(|| {
        let input = cx.new(|cx| TextInput::new(computer::name(), cx));
        let focus = input.focus_handle(cx);
        let blurred = cx.on_blur(&focus, window, |view, _, cx| take_name(view, cx));
        NameField {
            input,
            shown: None,
            _blurred: blurred,
        }
    });
    let name = &s.casting.receive_name;
    if field.shown.as_ref() != Some(name) {
        field.shown = Some(name.clone());
        let name = name.clone();
        field.input.update(cx, |input, cx| input.set_text(name, cx));
    }
    field.input.clone()
}

/// Take the name typed, fitted as a name is (`fields::fitted_name`).
fn take_name(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let Some(field) = &view.receive_name else {
        return;
    };
    let typed = fields::fitted_name(field.input.read(cx).text());
    if typed != cx.global::<Settings>().casting.receive_name {
        set(&setting::CASTING_RECEIVE_NAME, typed, cx);
    }
}

/// The senders paired with, each with Forget, after which it pairs again
/// with a PIN: one connected is told.
fn senders(cx: &mut Context<SettingsView>) -> Vec<Row> {
    Receiving::senders(cx)
        .into_iter()
        .map(|(id, name)| {
            let tag = format!("forget-sender-{name}");
            let forget = div().debug_selector(move || tag).child(
                Button::new(SharedString::from(format!("forget-sender-{id}")), "Forget").on_click(
                    cx.listener(move |_, _, _, cx| {
                        Receiving::forget_sender(&id, cx);
                        cx.notify();
                    }),
                ),
            );
            row(
                name,
                Some("Casts here; once forgotten, it's told, and asks for a PIN again".into()),
                forget,
            )
        })
        .collect()
}

/// Whether it looks for other Plays, and why it can't where it can't.
fn looking(s: &Settings, cx: &mut Context<SettingsView>) -> Row {
    let protocol = Protocol::Plays;
    let looking = Casting::protocols(cx)
        .into_iter()
        .find_map(|(found, looking)| (found == protocol).then_some(looking));
    let hint = match looking {
        Some(Looking::Failed(why)) => capitalized(&why),
        _ => protocol.finds().to_owned(),
    };
    row(
        "Look for other Plays",
        Some(hint.into()),
        div().debug_selector(|| "look-with-Plays".into()).child(
            Switch::new("look-with-Plays", s.casting.looks_with(protocol))
                .on_toggle(move |&on, _, cx| set(&fields::looking_with(protocol), on, cx)),
        ),
    )
}

/// The other Plays found, each with what it says it can do.
fn found(s: &Settings, theme: &Theme, cx: &mut Context<SettingsView>) -> Vec<Row> {
    let mut devices: Vec<_> = Casting::devices(cx)
        .iter()
        .filter(|device| device.kind == Protocol::Plays)
        .cloned()
        .collect();
    if devices.is_empty() {
        let (label, hint, tag) = if s.casting.looks_with(Protocol::Plays) {
            (
                "None yet",
                "Other Plays on this network show here as they're found.",
                "plays-none-yet",
            )
        } else {
            (
                "Not looking",
                "Turn Look for other Plays on to find them.",
                "plays-not-looking",
            )
        };
        let none = row(label, Some(hint.into()), div()).wrapped(|row| {
            div()
                .debug_selector(move || tag.into())
                .child(row)
                .into_any_element()
        });
        return vec![none];
    }
    devices.sort_by_cached_key(|device| (device.name.to_lowercase(), device.id.clone()));
    devices
        .into_iter()
        .map(|device| {
            let said = Casting::capabilities(cx, &device)
                .map_or_else(|| "Plays".to_owned(), |told| plays::said(&told));
            let tag = format!("found-plays-{}", device.name);
            row(
                device.name.clone(),
                Some(said.into()),
                div().text_sm().text_color(theme.text_muted),
            )
            .wrapped(|row| {
                div()
                    .debug_selector(move || tag)
                    .child(row)
                    .into_any_element()
            })
        })
        .collect()
}

/// The other Plays paired with, each with Forget, after which casting to
/// it asks for its PIN again: one found is asked to forget this one too.
fn paired(cx: &mut Context<SettingsView>) -> Vec<Row> {
    let Some(pairings) = cx
        .try_global::<AppPlaysPairings>()
        .map(|kept| Arc::clone(&kept.0))
    else {
        return Vec::new();
    };
    pairings
        .receivers()
        .into_iter()
        .map(|(id, name)| {
            let tag = format!("forget-plays-{name}");
            let forget = div().debug_selector(move || tag).child(
                Button::new(SharedString::from(format!("forget-plays-{id}")), "Forget")
                    .on_click(cx.listener(move |_, _, _, cx| plays::forget(&id, cx))),
            );
            row(
                name,
                Some("Paired with; once forgotten, it forgets this Plays too, and asks for its PIN again".into()),
                forget,
            )
        })
        .collect()
}

#[cfg(test)]
#[path = "tests/plays_on_plays_view.rs"]
mod tests;
