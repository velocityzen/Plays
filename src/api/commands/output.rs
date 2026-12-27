//! Commands and events for the audio outputs (`output.`).
//!
//! They list the outputs, and select the one that the app or a block plays
//! through.

use gpui::App;
use serde::Deserialize;
use serde_json::{Value, json};

use super::done;
use crate::api::args::{Arg, Kind};
use crate::api::events::{EventField, EventKind};
use crate::api::registry::{Args, Outcome, Scope, Spec};
use crate::api::target::{self, Target};
use crate::api::{Error, Run};
use crate::audio::{AudioEngine, Route, output_kind};
use crate::settings::{AudioDevice, Save, Settings};

/// The name of the choice that gives a block no output of its own. Menus and
/// the command palette show it.
pub const SAME_AS_APP: &str = "Same as the App";

/// What the output commands take: an output, or none.
const DEVICE: &[Arg] = &[
    Arg::optional(
        "id",
        Kind::Text,
        "The id of the output. Without it, Plays uses the default output of the system, or for a \
         block, the output of the app.",
    ),
    Arg::optional(
        "name",
        Kind::Text,
        "The name of the output. Give it for an output that is not connected now, and Plays waits \
         for it.",
    ),
];

/// The commands for the audio outputs.
pub const COMMANDS: &[Spec] = &[
    Spec::query(
        "output.ls",
        "List Outputs",
        "List the connected outputs, the picked output, and where the sound goes now.",
        Scope::App,
        "{outputs: [{id, name, kind}], device: {id, name} or null, route}: the connected outputs, \
         the picked output, and the route. The kind is AirPlay for a speaker on the network, and \
         null for other outputs. The device is null for the default output of the system. The \
         route is {playing: {device, rate, channels, instead_of}}, {waiting: name}, {opening: \
         name} or {unavailable: why}. While the default output of the system plays in place of the \
         picked output, instead_of names the picked output.",
        |_, _, cx| Ok(listing(cx)),
    )
    .keywords(&[
        "list",
        "ls",
        "sound",
        "speakers",
        "headphones",
        "audio device",
    ]),
    Spec::app_with(
        "output.set_device",
        "Output Device",
        "Play the sound of the app through an output, or through the default output of the system. \
         If a Bluetooth output is paired but not connected, Plays connects it.",
        DEVICE,
        |args, cx| {
            let device = device(args, cx)?;
            if let Some(device) = &device {
                AudioEngine::connect_bluetooth(device, cx);
            }
            Settings::update(cx, Save::Now, |settings| {
                settings.audio_output.device = device
            });
            done()
        },
    )
    .tells(&["output.route_changed", "app.settings.changed"])
    .keywords(&[
        "sound",
        "speakers",
        "headphones",
        "audio device",
        "bluetooth",
        "airplay",
    ])
    // The output picked, or null for the system's default.
    .state(|_, cx| Ok(json!(cx.global::<Settings>().audio_output.device))),
    Spec::custom_with(
        "output.set_block_device",
        "Block Output Device",
        "Play the sound of the block through its own output, or through the output of the app \
         again.",
        Scope::Block,
        DEVICE,
        pick_block_device,
    )
    .keywords(&[
        "sound",
        "speakers",
        "headphones",
        "audio device",
        "bluetooth",
        "airplay",
    ])
    // Its own output, or null for the app's.
    .state(|target, cx| target::read_block(target, cx, |block, _| json!(block.sound_device()))),
];

/// Play the block named, or the one keys go to, through the output `args`
/// name, or the app's.
fn pick_block_device(args: Args, target: &Target, cx: &mut App) -> Outcome {
    let device = device(args, cx)?;
    let (window, block) = target::block(target, cx)?;
    if let Some(device) = &device {
        AudioEngine::connect_bluetooth(device, cx);
    }
    let id = block.entity_id();
    window
        .update(cx, |player_window, _, cx| {
            player_window.set_block_sound(id, device, cx)
        })
        .map_err(|_| Error::failed("the window has closed"))?;
    done()
}

/// The events for the audio outputs.
pub const EVENTS: &[EventKind] = &[
    EventKind::app(
        "output.devices_changed",
        "Outputs were connected or disconnected.",
        &[EventField::new(
            "outputs",
            "The outputs connected now, as `output.ls` lists them.",
        )],
    )
    .causes(&["an output connected or disconnected"]),
    EventKind::app(
        "output.route_changed",
        "The sound of the app now goes somewhere else.",
        &[EventField::new(
            "route",
            "Where the sound goes now, as `output.ls` says.",
        )],
    )
    .causes(&["the system's own output changing"]),
];

/// Returns the value of `output.ls`: the connected outputs, the selected one,
/// and where the sound goes now.
pub fn listing(cx: &App) -> Value {
    let outputs: Vec<Value> = AudioEngine::devices(cx)
        .iter()
        .map(|device| {
            json!({
                "id": device.id,
                "name": device.name,
                "kind": output_kind(&device.id),
            })
        })
        .collect();
    json!({
        "outputs": outputs,
        "device": cx.global::<Settings>().audio_output.device,
        "route": route(AudioEngine::route(cx)),
    })
}

/// Where the sound goes, as `output.ls` says.
fn route(route: Option<&Route>) -> Value {
    match route {
        Some(Route::Device { playing, missing }) => json!({"playing": {
            "device": playing.name,
            "rate": playing.rate,
            "channels": playing.channels,
            "instead_of": missing,
        }}),
        Some(Route::Waiting(name)) => json!({"waiting": name}),
        Some(Route::Opening(name)) => json!({"opening": name}),
        Some(Route::Unavailable(why)) => json!({"unavailable": why}),
        None => json!({"unavailable": "there's no sound"}),
    }
}

#[derive(Deserialize)]
struct Pick {
    id: Option<String>,
    name: Option<String>,
}

/// The output `args` name: one listed, by id, or any by id and name.
fn device(args: Args, cx: &App) -> Result<Option<AudioDevice>, Error> {
    let Pick { id, name } = args.read()?;
    let Some(id) = id else {
        return match name {
            Some(_) => Err(Error::bad_args(args.command, "name goes with an id")),
            None => Ok(None),
        };
    };
    let name = match name {
        Some(name) => name,
        None => AudioEngine::devices(cx)
            .iter()
            .find(|device| device.id == id)
            .map(|device| device.name.clone())
            .ok_or_else(|| Error::not_found("output", id.clone()))?,
    };
    Ok(Some(AudioDevice { id, name }))
}

/// Returns the action that selects the output of the app. `None` selects the
/// default output of the system.
pub fn set_device(device: Option<&AudioDevice>) -> Run {
    Run::with("output.set_device", output(device))
}

/// Returns the action that selects the output of the active block. `None`
/// selects the output of the app.
pub fn set_block_device(device: Option<&AudioDevice>) -> Run {
    Run::with("output.set_block_device", output(device))
}

/// The arguments the output commands take for `device`: by id and name,
/// as it may be one not connected now.
fn output(device: Option<&AudioDevice>) -> Value {
    device.map_or(
        Value::Null,
        |device| json!({"id": device.id, "name": device.name}),
    )
}

#[cfg(test)]
#[path = "tests/output.rs"]
mod tests;
