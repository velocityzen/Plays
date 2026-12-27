//! Commands and events for casting (`cast.`), which plays a block on a TV or a
//! speaker on the network.
//!
//! They list the devices, start and stop casting, and pair with a device. They
//! also turn on or off whether other Plays can cast to this one.

use std::collections::BTreeMap;

use gpui::App;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{Switch, done};
use crate::api::Error;
use crate::api::args::{Arg, Kind};
use crate::api::events::{EventField, EventKind};
use crate::api::registry::{Args, Outcome, Scope, Spec};
use crate::api::target::{self, Target};
use crate::cast::{Casting, Device, Protocol, Shows, plays};
use crate::settings::{Save, Settings};

/// Which device: its id, and how it's reached for an id two share.
const DEVICE: &[Arg] = &[
    Arg::required("device", Kind::Text, "The id of the device."),
    Arg::optional(
        "kind",
        Kind::Text,
        "How Plays reaches the device, such as Chromecast, AirPlay, DLNA or Roon. Give it for an \
         id that two devices share.",
    ),
];

/// The commands for casting.
pub const COMMANDS: &[Spec] = &[
    Spec::query(
        "cast.ls",
        "List Devices",
        "List the TVs and speakers that Plays found on the network to play on, by how Plays \
         reaches them.",
        Scope::App,
        "{Chromecast?: [{id, name, shows}], AirPlay?: […], DLNA?: […], Plays?: [{id, name, \
         shows, capabilities?: {decodes, hdr, screen, channels}}], Roon?: […]}: the devices found \
         for each protocol, in order of name. The shows field is video for a TV, sound for a \
         speaker, and music for an output of a Roon Server, which plays songs but not the sound \
         of a video. Another Plays has capabilities too: the video codecs its hardware decodes (ProRes by \
         each kind, as \"ProRes 422 HQ\"), the HDR its screen shows (PQ, HLG), its largest \
         screen as [width, height] and its sound's channels, the last two null where it does not \
         say. A protocol with no devices found is not there.",
        |_, _, cx| Ok(found(cx)),
    )
    .keywords(&[
        "list",
        "ls",
        "cast",
        "tv",
        "chromecast",
        "airplay",
        "dlna",
        "plays",
        "roon",
        "speaker",
    ]),
    Spec::block_with(
        "cast.to",
        "Play On",
        "Play the block on a TV or speaker that Plays found on the network, from its current \
         position. A paused block starts to play there, and one that ended plays from its start. \
         A Roon Server that Plays is not enabled in asks its user to enable Plays first.",
        DEVICE,
        |args, block, _, cx| {
            let device = find(args, block.casting(), cx)?;
            block.cast_to(Some(device), cx);
            done()
        },
    )
    .tells(&["cast.started", "block.playback.playing"])
    .keywords(&[
        "cast",
        "tv",
        "chromecast",
        "airplay",
        "dlna",
        "roon",
        "speaker",
        "stream",
    ])
    // The device it casts to, if any.
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| {
            json!(block.casting().map(|device| json!({
                "id": device.id,
                "kind": device.kind,
                "name": device.name,
            })))
        })
    }),
    Spec::block(
        "cast.stop",
        "Play Here",
        "Stop casting the block, and play it here from the position that the device reached. A \
         block that was paused before the cast stays paused if the device did not play it yet.",
        |block, _, cx| block.cast_to(None, cx),
    )
    .tells(&["cast.ended", "block.playback.paused"])
    .keywords(&["cast", "stop casting", "disconnect", "this computer"]),
    Spec::custom_with(
        "cast.pair",
        "Pair and Play On",
        "Pair with a TV that shows a PIN for you to type, such as an Apple TV, or that asks for \
         its password. Then play the block on it.",
        Scope::Block,
        DEVICE,
        pair_with,
    )
    .keywords(&["cast", "pin", "code", "password", "apple tv", "airplay"]),
    Spec::custom_with(
        "cast.trust",
        "Trust and Play On",
        "Ask whether to trust a Chromecast or another Cast device that shows another \
         certificate than when Plays last played on it. If you trust it, play the block on it.",
        Scope::Block,
        DEVICE,
        trust_with,
    )
    .keywords(&["cast", "certificate", "trust", "chromecast", "google tv"]),
    Spec::app(
        "cast.receiving.toggle",
        "Let Other Plays Cast Here/Stop",
        "Let other Plays on the network cast here, or stop. What each casts plays in a window \
         of its own, named after it, a block for each of its blocks. Settings → Plays on Plays \
         does the same.",
        |cx| switch_receiving(Switch::Toggle, cx),
    )
    .tells(RECEIVING_TELLS)
    .keywords(RECEIVING_KEYWORDS)
    .state(|_, cx| Ok(json!(cx.global::<Settings>().casting.receive))),
    Spec::app(
        "cast.receiving.on",
        "Let Other Plays Cast Here",
        "Let other Plays on the network find this one and cast to it. The first cast from each \
         asks for a PIN that this one shows. What each casts plays in a window of its own, named \
         after it, a block for each of its blocks. Settings → Plays on Plays does the same.",
        |cx| switch_receiving(Switch::On, cx),
    )
    .tells(&["app.settings.changed", "cast.receiving.on"])
    .keywords(RECEIVING_KEYWORDS),
    Spec::app(
        "cast.receiving.off",
        "Stop Letting Other Plays Cast Here",
        "Stop other Plays on the network from finding this one and casting to it. What they cast \
         stops being driven by them, and its windows stay open. Settings → Plays on Plays does \
         the same.",
        |cx| switch_receiving(Switch::Off, cx),
    )
    .tells(&["app.settings.changed", "cast.receiving.off"])
    .keywords(RECEIVING_KEYWORDS),
];

const RECEIVING_TELLS: &[&str] = &[
    "app.settings.changed",
    "cast.receiving.on",
    "cast.receiving.off",
];

const RECEIVING_KEYWORDS: &[&str] = &["plays", "receive", "receiver", "network", "share"];

/// What turns receiving on or off besides its commands.
const RECEIVING_SET: &str = "a change to letting other Plays cast here in Settings → Plays on \
                             Plays, importing a settings file, or resetting every setting";

fn switch_receiving(switch: Switch, cx: &mut App) {
    Settings::update(cx, Save::Now, |settings| {
        settings.casting.receive = switch.turn(settings.casting.receive);
    });
}

/// The events for casting.
pub const EVENTS: &[EventKind] = &[
    EventKind::app(
        "cast.devices_changed",
        "TVs or speakers to cast to appeared on the network, or left it.",
        &[EventField::new(
            "devices",
            "The devices found now, as `cast.ls` lists them.",
        )],
    )
    .causes(&["devices that appear on the network or leave it"]),
    EventKind::block(
        "cast.started",
        "A block started to play on a TV or speaker.",
        &[EventField::new(
            "device",
            "The device, with its id, kind and name.",
        )],
    )
    .causes(&["a TV paired with `cast.pair`, after you type its PIN"]),
    EventKind::block(
        "cast.ended",
        "A block stopped playing on a TV or speaker.",
        &[EventField::new(
            "device",
            "The device that the block played on, with its id, kind and name.",
        )],
    )
    .causes(&["the device stopping or leaving the network"]),
    EventKind::app(
        "cast.receiving.on",
        "Other Plays on the network began to be let cast here.",
        &[],
    )
    .causes(&[RECEIVING_SET]),
    EventKind::app(
        "cast.receiving.off",
        "Other Plays on the network stopped being let cast here.",
        &[],
    )
    .causes(&[RECEIVING_SET]),
];

/// Returns the devices found to cast to, in the form that `cast.ls` returns.
///
/// This is an object with a list for each protocol that has devices. Each list
/// is sorted by name.
pub fn found(cx: &App) -> Value {
    // `Casting` keeps them by name, so each protocol's are too.
    let mut found: BTreeMap<Protocol, Vec<&Device>> = BTreeMap::new();
    for device in Casting::devices(cx) {
        found.entry(device.kind).or_default().push(device);
    }
    let found: Map<String, Value> = found
        .into_iter()
        .map(|(kind, devices)| {
            let devices: Vec<Value> = devices
                .into_iter()
                .map(|device| {
                    let shows = match device.shows {
                        Shows::Video => "video",
                        Shows::Sound => "sound",
                        Shows::Music => "music",
                    };
                    let mut listed = json!({"id": device.id, "name": device.name, "shows": shows});
                    if let Some(capabilities) = Casting::capabilities(cx, device) {
                        listed["capabilities"] = plays::to_json(&capabilities);
                    }
                    listed
                })
                .collect();
            (kind.name().to_owned(), Value::from(devices))
        })
        .collect();
    Value::Object(found)
}

#[derive(Deserialize)]
struct To {
    device: String,
    kind: Option<String>,
}

/// The device `args` name, among those found and the one the block casts
/// to, `casting`, which stays one while it isn't found.
fn find(args: Args, casting: Option<&Device>, cx: &App) -> Result<Device, Error> {
    let To { device, kind } = args.read()?;
    let is = |found: &&Device| {
        found.id == device
            && kind
                .as_deref()
                .is_none_or(|kind| kind.eq_ignore_ascii_case(found.kind.name()))
    };
    Casting::devices(cx)
        .iter()
        .chain(casting)
        .find(is)
        .cloned()
        .ok_or_else(|| Error::not_found("device", device.clone()))
}

/// Asks the user whether to trust the new certificate of the device, over the
/// window of the block. If the user agrees, the block casts there again.
fn trust_with(args: Args, target: &Target, cx: &mut App) -> Outcome {
    let (window, block) = target::block(target, cx)?;
    let device = find(args, block.read(cx).casting(), cx)?;
    window
        .update(cx, |player_window, window, cx| {
            player_window.trust(&block, device, window, cx)
        })
        .map_err(|_| Error::failed("the window has closed"))?;
    done()
}

/// Asks for the PIN that the device shows, over the window of the block. The
/// block then casts there.
fn pair_with(args: Args, target: &Target, cx: &mut App) -> Outcome {
    let (window, block) = target::block(target, cx)?;
    let device = find(args, block.read(cx).casting(), cx)?;
    window
        .update(cx, |player_window, _, cx| {
            player_window.pair(&block, device, cx)
        })
        .map_err(|_| Error::failed("the window has closed"))?;
    done()
}
