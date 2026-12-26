//! Casting: the protocols that look for TVs and speakers to cast to, the
//! devices they have found, with what each shows, the AirPlay TVs paired
//! with and the Roon Servers Plays is enabled in, and how subtitles go. Other Plays have a pane of their own
//! (`plays_on_plays_view`).

use gpui::prelude::*;
use gpui::{App, Context, SharedString, Window, div};

use super::form::{Group, Row, group, row, row_for, set};
use super::{Pane, SettingsView};
use crate::audio::{AudioEngine, airplay_id, forget_receiver};
use crate::cast::{AppPairings, AppRoonServers, Casting, Device, Looking, Protocol, Shows};
use crate::player_window::all;
use crate::settings::fields::setting;
use crate::settings::{Settings, fields};
use media::output::DeviceInfo;
use ui::components::{Button, Switch};
use ui::sentence::capitalized;
use ui::theme::Theme;
use ui::theme::settings::CASTING_COLOR;

pub(super) struct CastingPane;

impl Pane for CastingPane {
    fn name(&self) -> &'static str {
        "Casting"
    }

    fn icon(&self) -> &'static str {
        "cast"
    }

    fn color(&self) -> u32 {
        CASTING_COLOR
    }

    fn content(
        &self,
        _: &mut SettingsView,
        s: &Settings,
        theme: &Theme,
        _: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Vec<Group> {
        let protocols: Vec<_> = Casting::protocols(cx)
            .into_iter()
            .filter(|(protocol, _)| *protocol != Protocol::Plays)
            .collect();
        let looking = protocols
            .iter()
            .any(|(_, looking)| *looking != Looking::Off);
        let switches = protocols
            .into_iter()
            .map(|(protocol, looking)| {
                let hint = match looking {
                    Looking::Failed(why) => capitalized(&why),
                    Looking::Off | Looking::On => protocol.finds().to_owned(),
                };
                row(
                    protocol.name(),
                    Some(hint.into()),
                    div()
                        .debug_selector(move || format!("look-with-{protocol}"))
                        .child(
                            Switch::new(protocol.name(), s.casting.looks_with(protocol)).on_toggle(
                                move |&on, _, cx| set(&fields::looking_with(protocol), on, cx),
                            ),
                        ),
                )
            })
            .collect();

        let airplay_looks = s.casting.looks_with(Protocol::AirPlay);
        let mut found: Vec<Row> = found_devices(
            Casting::devices(cx),
            AudioEngine::devices(cx),
            airplay_looks,
        )
        .into_iter()
        .map(|device| {
            let Found {
                name,
                kind,
                shows: what,
            } = device;
            let tag = format!("found-{kind}-{name}");
            row(
                name,
                Some(kind.name().into()),
                div()
                    .flex_none()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child(shows(what)),
            )
            .wrapped(|row| {
                div()
                    .debug_selector(move || tag)
                    .child(row)
                    .into_any_element()
            })
        })
        .collect();
        if found.is_empty() {
            let (label, hint) = if looking {
                (
                    "None yet",
                    "TVs and speakers on this network show here as they're found",
                )
            } else {
                ("Not looking", "Turn a protocol on to find TVs and speakers")
            };
            found.push(row(label, Some(hint.into()), div()));
        }

        let subtitles = row_for(
            &setting::CASTING_DRAW_TEXT_SUBTITLES,
            Some("They look as they do in Plays, but the video is re-encoded".into()),
            div().debug_selector(|| "draw-text-subtitles".into()).child(
                Switch::new("draw-text-subtitles", s.casting.draw_text_subtitles)
                    .on_toggle(|&on, _, cx| set(&setting::CASTING_DRAW_TEXT_SUBTITLES, on, cx)),
            ),
        )
        .found_by(["burn in"]);
        let mut groups = vec![
            group(Some("Look for devices with"), switches),
            group(Some("Found"), found),
        ];
        let paired = paired(cx);
        if !paired.is_empty() {
            groups.push(group(Some("Paired"), paired));
        }
        groups.push(group(Some("Subtitles"), vec![subtitles]));
        groups
    }
}

/// The blocks cast to a device that `is` one forgotten play here again.
fn cast_here(is: impl Fn(&Device) -> bool, cx: &mut App) {
    for view in all::views(cx) {
        view.update(cx, |view, cx| {
            if view.casting().is_some_and(&is) {
                view.cast_to(None, cx);
            }
        });
    }
}

/// Forget the AirPlay TV or the Roon Server `id`, neither played through
/// (`forget_receiver`) nor cast to any more.
fn forget(kind: Protocol, id: &str, cx: &mut App) {
    if kind == Protocol::Roon {
        if let Some(kept) = cx.try_global::<AppRoonServers>() {
            kept.0.forget(id);
        }
        // Its outputs have ids of their own; a house has one server.
        cast_here(|device| device.kind == kind, cx);
        Casting::refresh(cx);
    } else {
        forget_receiver(id, cx);
        cast_here(|device| device.kind == kind && device.id == id, cx);
    }
}

/// The AirPlay TVs paired with and the Roon Servers Plays is enabled in, by
/// name, each of which can be forgotten, to ask for its PIN, its password
/// or to be let in again.
fn paired(cx: &mut Context<SettingsView>) -> Vec<Row> {
    let tvs = (cx.try_global::<AppPairings>()).map(|kept| kept.0.paired());
    let servers = (cx.try_global::<AppRoonServers>()).map(|kept| kept.0.servers());
    let of = |kind: Protocol, kept: Option<Vec<(String, String)>>| {
        (kept.into_iter().flatten()).map(move |(id, name)| (name, kind, id))
    };
    let mut paired: Vec<_> = of(Protocol::AirPlay, tvs)
        .chain(of(Protocol::Roon, servers))
        .collect();
    paired.sort_by_cached_key(|(name, kind, id)| (name.to_lowercase(), *kind, id.clone()));
    paired
        .into_iter()
        .map(|(name, kind, id)| {
            // Tests find its button by its name: "forget-{name}", which
            // only test builds make.
            let button = div().debug_selector(|| format!("forget-{name}")).child(
                Button::new(SharedString::from(format!("forget-{id}")), "Forget").on_click(
                    cx.listener(move |_, _, _, cx| {
                        forget(kind, &id, cx);
                        cx.notify();
                    }),
                ),
            );
            row(name, Some(kind.name().into()), button)
        })
        .collect()
}

/// What a device found shows.
/// A device found, as Settings lists it.
#[derive(Clone, PartialEq, Debug)]
struct Found {
    name: String,
    kind: Protocol,
    shows: Shows,
}

/// What the protocols found, by name: the devices to cast to but other
/// Plays, and while AirPlay looks, the AirPlay speakers among the
/// `outputs`, which play as outputs instead (an Apple TV, cast to as
/// well, listed once). So a device found by two protocols, as a speaker
/// with AirPlay and DLNA, is listed with each.
fn found_devices(devices: &[Device], outputs: &[DeviceInfo], airplay_looks: bool) -> Vec<Found> {
    let cast_to = |id: &str| {
        devices
            .iter()
            .any(|device| device.kind == Protocol::AirPlay && device.id == id)
    };
    let speakers = outputs
        .iter()
        .filter(|_| airplay_looks)
        .filter_map(|output| {
            let id = airplay_id(&output.id)?;
            (!cast_to(id)).then(|| Found {
                name: output.name.clone(),
                kind: Protocol::AirPlay,
                shows: Shows::Sound,
            })
        });
    let mut found: Vec<Found> = devices
        .iter()
        .filter(|device| device.kind != Protocol::Plays)
        .map(|device| Found {
            name: device.name.clone(),
            kind: device.kind,
            shows: device.shows,
        })
        .chain(speakers)
        .collect();
    found.sort_by_cached_key(|device| (device.name.to_lowercase(), device.kind));
    found
}

fn shows(shows: Shows) -> &'static str {
    match shows {
        Shows::Video => "Video",
        Shows::Sound => "Audio only",
        Shows::Music => "Music only",
    }
}

#[cfg(test)]
#[path = "tests/casting_view.rs"]
mod tests;
