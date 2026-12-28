//! Events, which report what changes in the app, its windows and their blocks.
//!
//! An event is a JSON object, `{type, payload}`. The payload of an event about
//! a window starts with `window_id` and `window_title`. For an event about a
//! block, `block_id` and `block_title` follow. Readers must ignore events and
//! fields that they do not know, so that later versions can add more.
//!
//! # Listeners
//!
//! A listener hears the events of a [`Scope`]: the app, one window, or
//! everything. The command line listens over the socket.
//!
//! A listener hears the positions of blocks only if it asks for them, at most
//! once a second for each block. An event gives a position as a part of the
//! file from 0 to 1, in seconds, and as the number of a frame ([`playhead`]).
//!
//! A listener can also set a cue ([`cues`]). A cue reports once that a block
//! reached a time or a frame, and only the listener that set it hears it.
//!
//! # How changes are found
//!
//! [`look`] compares the app with what it saw the last time, and sends an
//! event for each difference. The app calls it after anything that can change
//! a window, a block, an output or a device (`crate::app::changes`). Each
//! change is therefore reported once, whether a command, a click or the file
//! itself caused it. Nothing is compared while no one listens.
//!
//! Some events do not come from [`look`]:
//!
//! - Changes of settings are sent as soon as the settings change.
//! - A block that plays reports its position as it ticks ([`moved`]).
//! - Commands and clients of the socket are reported directly
//!   ([`command_run`], [`client_connected`], [`client_left`]).
//! - As the app quits, [`quit`] reports that each window closes. Then it sends
//!   `app.quit` to every listener.

pub mod cues;
pub mod kinds;
mod seen;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::channel::mpsc::UnboundedSender;
use gpui::{App, Global};
use serde::ser::{Serialize, SerializeStruct, Serializer};
use serde_json::{Value, json};

pub use kinds::{EventField, EventKind, Heard};
pub use seen::{
    APP_PANELS, BLOCK_PANELS, BlockSeen, PanelEvents, Seen, TRACKS, WINDOW_PANELS, WindowSeen,
    playhead,
};

use super::commands::{self, cast, output};
use super::{Invocation, target};
use crate::equalizer::OwnPresets;
use crate::hotkeys::{self, Hotkeys};
use crate::id::Id;
use crate::settings::{FloatOnTop, Settings, fields};

/// The shortest time between two reports of the position of one block.
pub const POSITION_EVERY: Duration = Duration::from_secs(1);

/// The kind of the event of a cue. Its type in JSON is the name of the cue.
pub const CUE: &str = "cue";

/// A change in the app. In JSON, it is `{type, payload}`.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub kind: &'static str,
    pub payload: Value,
    /// A cue's name, its type: for a `CUE`.
    cue: Option<Arc<str>>,
    /// Who hears it.
    reach: Reach,
}

impl Serialize for Event {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut event = serializer.serialize_struct("Event", 2)?;
        event.serialize_field("type", self.name())?;
        event.serialize_field("payload", &self.payload)?;
        event.end()
    }
}

/// Who hears an event: those listening to the app's, those listening to
/// one of `windows`, and those listening to all; or `everyone`.
#[derive(Clone, Debug, Default, PartialEq)]
struct Reach {
    app: bool,
    windows: Vec<Id>,
    everyone: bool,
}

impl Event {
    /// Returns the type of the event in JSON. This is the name of the cue for
    /// a cue, and `kind` for other events.
    pub fn name(&self) -> &str {
        self.cue.as_deref().unwrap_or(self.kind)
    }

    /// The cue `name` reached, with `payload`: told only to the listener
    /// that set it.
    fn cue(name: Arc<str>, payload: Value) -> Self {
        Self {
            kind: CUE,
            payload,
            cue: Some(name),
            reach: Reach::default(),
        }
    }

    /// One of the app's.
    fn app(kind: &'static str, payload: Value) -> Self {
        Self {
            kind,
            payload,
            cue: None,
            reach: Reach {
                app: true,
                ..Reach::default()
            },
        }
    }

    /// One every listener hears, whatever it listens to: the app quitting.
    fn to_everyone(kind: &'static str, payload: Value) -> Self {
        Self {
            kind,
            payload,
            cue: None,
            reach: Reach {
                app: true,
                windows: Vec::new(),
                everyone: true,
            },
        }
    }

    /// One of `window`'s.
    fn window(kind: &'static str, window: &WindowSeen, payload: Value) -> Self {
        Self {
            kind,
            payload: with_ids(payload, window, None),
            cue: None,
            reach: Reach {
                windows: vec![window.id],
                ..Reach::default()
            },
        }
    }

    /// One of `window`'s that the app's listeners hear too: its opening,
    /// closing and label, as the windows are the app's.
    fn of_window(kind: &'static str, window: &WindowSeen, payload: Value) -> Self {
        let mut event = Self::window(kind, window, payload);
        event.reach.app = true;
        event
    }

    /// One of `block`'s, in `window`.
    fn block(kind: &'static str, window: &WindowSeen, block: &BlockSeen, payload: Value) -> Self {
        Self {
            kind,
            payload: with_ids(payload, window, Some(block)),
            cue: None,
            reach: Reach {
                windows: vec![window.id],
                ..Reach::default()
            },
        }
    }

    /// Returns `true` if a listener with the scope `scope` hears this event.
    pub fn heard_in(&self, scope: Scope) -> bool {
        match scope {
            Scope::All => true,
            Scope::App => self.reach.app,
            Scope::Window(id) => self.reach.everyone || self.reach.windows.contains(&id),
        }
    }
}

/// `payload` with `window`'s id and title, and `block`'s, put first.
fn with_ids(payload: Value, window: &WindowSeen, block: Option<&BlockSeen>) -> Value {
    let mut ids = serde_json::Map::new();
    ids.insert("window_id".into(), json!(window.id.to_string()));
    ids.insert("window_title".into(), json!(window.title));
    if let Some(block) = block {
        ids.insert("block_id".into(), json!(block.id.to_string()));
        ids.insert("block_title".into(), json!(block.title));
    }
    if let Value::Object(fields) = payload {
        ids.extend(fields);
    }
    Value::Object(ids)
}

/// The events that a listener hears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The events of the app.
    ///
    /// They cover the windows that open, close, get a label or come to the
    /// front, the audio outputs, and the devices to cast to. They also cover
    /// settings, keys, commands that run, and clients of the socket.
    App,
    /// The events of one window, of its blocks, and of how they play.
    Window(Id),
    /// All events.
    All,
}

/// Someone listening.
struct Listening {
    scope: Scope,
    /// It asked for positions.
    positions: bool,
    sender: UnboundedSender<Event>,
}

impl Listening {
    fn hears(&self, event: &Event) -> bool {
        event.heard_in(self.scope) && (event.kind != "block.playback.position" || self.positions)
    }
}

/// Who listens, and what was seen last, to tell what changed since.
#[derive(Default)]
struct Events {
    listening: Vec<Listening>,
    /// What the last look saw; none while no one listens.
    seen: Option<Seen>,
    /// The settings as last told.
    settings: Option<Settings>,
    /// When each block's position was told last, and what it was.
    told: HashMap<Id, (Instant, f64)>,
}

impl Global for Events {}

/// Starts to send events for changes of the settings and of the keys. Call it
/// once, as the app starts.
pub fn register(cx: &mut App) {
    cx.observe_global::<Settings>(settings_changed).detach();
    cx.observe_global::<OwnPresets>(presets_changed).detach();
}

/// Starts to listen to the events of `scope`, and returns the receiver for
/// them.
///
/// `positions` is the same as in [`listen_into`]. Drop the receiver to stop.
#[cfg(test)]
pub fn listen(
    scope: Scope,
    positions: bool,
    cx: &mut App,
) -> futures::channel::mpsc::UnboundedReceiver<Event> {
    let (sender, receiver) = futures::channel::mpsc::unbounded();
    listen_into(scope, positions, sender, cx);
    receiver
}

/// Starts to listen to the events of `scope`, and sends them to `sender`.
///
/// If `positions` is `true`, the listener also hears the positions of blocks,
/// from their current positions on. It does not hear a current position that
/// was already sent to another listener. Pass a clone of `sender` to
/// [`cues::cue`] to set cues for this listener. Close the receiver to stop.
pub fn listen_into(scope: Scope, positions: bool, sender: UnboundedSender<Event>, cx: &mut App) {
    if !listened(cx) {
        // What changes is told from now on.
        let seen = see(cx);
        let settings = cx.global::<Settings>().clone();
        let events = cx.default_global::<Events>();
        events.seen = Some(seen);
        events.settings = Some(settings);
    }
    cx.default_global::<Events>().listening.push(Listening {
        scope,
        positions,
        sender,
    });
    if positions {
        // Where each block is, to start with.
        look(cx);
    }
}

/// Whether anyone listens, forgetting those who stopped; when no one does,
/// what was seen is forgotten too.
fn listened(cx: &mut App) -> bool {
    let Some(events) = cx.try_global::<Events>() else {
        return false;
    };
    if events.listening.iter().all(|l| !l.sender.is_closed()) {
        return !events.listening.is_empty();
    }
    let events = cx.global_mut::<Events>();
    events
        .listening
        .retain(|listening| !listening.sender.is_closed());
    if events.listening.is_empty() {
        *events = Events::default();
    }
    !events.listening.is_empty()
}

/// Returns the number of listeners. It removes those that stopped before it
/// counts.
#[cfg(test)]
pub fn listeners(cx: &mut App) -> usize {
    if !listened(cx) {
        return 0;
    }
    cx.global::<Events>().listening.len()
}

/// Tell `event` to those who hear it.
fn tell(event: &Event, cx: &App) {
    #[cfg(test)]
    kinds::check(event);
    let Some(events) = cx.try_global::<Events>() else {
        return;
    };
    for listening in events.listening.iter().filter(|l| l.hears(event)) {
        listening.sender.unbounded_send(event.clone()).ok();
    }
}

/// Compares the app with what it saw the last time, and sends an event for
/// each difference.
///
/// It also sends the positions that are due, and removes the cues of blocks
/// that closed. It does nothing if no one listens.
///
/// Do not call it while a window or a block is being updated, because it reads
/// all of them.
pub fn look(cx: &mut App) {
    if !listened(cx) {
        return;
    }
    #[cfg(test)]
    {
        cx.default_global::<Looked>().0 += 1;
    }
    let seen = see(cx);
    let events = cx.global_mut::<Events>();
    let old = events.seen.replace(seen.clone()).unwrap_or_default();
    for event in seen::changes(&old, &seen) {
        tell(&event, cx);
    }
    positions(&seen, cx);
    let open: Vec<Id> = seen
        .windows
        .iter()
        .flat_map(|window| window.blocks.iter().map(|block| block.id))
        .collect();
    cues::forget_closed(&open, cx);
}

/// What the app is like now.
fn see(cx: &mut App) -> Seen {
    let front =
        target::front_window(cx).and_then(|window| Some(target::read(window, cx).ok()?.id()));
    let windows = target::windows(cx)
        .into_iter()
        .filter_map(|window| {
            window
                .update(cx, |player_window, window, cx| {
                    player_window.seen(window, cx)
                })
                .ok()
        })
        .collect();
    let outputs = output::listing(cx);
    Seen {
        outputs: outputs["outputs"].clone(),
        route: outputs["route"].clone(),
        devices: cast::found(cx),
        windows,
        front,
    }
}

/// Sends the last events, as the app quits.
///
/// It sends what changed since the last look. Then it reports that each block
/// and each window closes. Last, it sends `app.quit`, which every listener
/// hears. The socket must write these events itself, because no other task
/// runs after this.
pub fn quit(cx: &mut App) {
    if !listened(cx) {
        return;
    }
    look(cx);
    let Some(seen) = cx.global::<Events>().seen.clone() else {
        return;
    };
    let closed = Seen {
        windows: Vec::new(),
        front: None,
        ..seen.clone()
    };
    for event in seen::changes(&seen, &closed) {
        tell(&event, cx);
    }
    tell(&Event::to_everyone("app.quit", json!({})), cx);
}

/// The number of times that the app was compared, for tests.
#[cfg(test)]
#[derive(Default)]
pub struct Looked(pub usize);

#[cfg(test)]
impl Global for Looked {}

/// Tell where each block that has opened is, to those who asked, at most
/// once every `POSITION_EVERY`, and only once it has moved.
fn positions(seen: &Seen, cx: &mut App) {
    let now = ui::now(cx);
    let events = cx.global_mut::<Events>();
    if !events.listening.iter().any(|listening| listening.positions) {
        events.told.clear();
        return;
    }
    let mut told = std::mem::take(&mut events.told);
    told.retain(|id, _| {
        seen.windows
            .iter()
            .any(|window| window.blocks.iter().any(|block| block.id == *id))
    });
    for window in &seen.windows {
        for block in window.blocks.iter().filter(|block| block.opened.is_some()) {
            if due(&told, block.id, block.position, now) {
                told.insert(block.id, (now, block.position));
                tell(&position_at(window, block, block.position), cx);
            }
        }
    }
    cx.global_mut::<Events>().told = told;
}

/// Returns `true` if a listener asked for the positions of blocks.
pub fn positions_wanted(cx: &App) -> bool {
    cx.try_global::<Events>().is_some_and(|events| {
        (events.listening.iter())
            .any(|listening| listening.positions && !listening.sender.is_closed())
    })
}

/// Reports that the block `id` is at `position`, in seconds.
///
/// A block calls it as it ticks. The event goes to the listeners that asked
/// for positions, at most once in [`POSITION_EVERY`], and only if the position
/// changed. It does nothing until [`look`] saw that the file of the block
/// opened.
pub fn moved(id: Id, position: f64, cx: &mut App) {
    let now = ui::now(cx);
    let Some(events) = cx.try_global::<Events>() else {
        return;
    };
    let Some(seen) = &events.seen else {
        return;
    };
    let found = seen.windows.iter().find_map(|window| {
        let block = window.blocks.iter().find(|block| block.id == id)?;
        Some((window, block))
    });
    let Some((window, block)) = found.filter(|(_, block)| block.opened.is_some()) else {
        return;
    };
    if !due(&events.told, id, position, now) {
        return;
    }
    let event = position_at(window, block, position);
    cx.global_mut::<Events>().told.insert(id, (now, position));
    tell(&event, cx);
}

/// Whether where the block `id` is, `position`, is due to be told `now`:
/// never told, or told `POSITION_EVERY` before and moved since.
fn due(told: &HashMap<Id, (Instant, f64)>, id: Id, position: f64, now: Instant) -> bool {
    told.get(&id)
        .is_none_or(|&(at, was)| now.duration_since(at) >= POSITION_EVERY && was != position)
}

/// That `block`, in `window`, is at `position`.
fn position_at(window: &WindowSeen, block: &BlockSeen, position: f64) -> Event {
    let mut payload = block.playhead(position);
    payload["duration"] = json!(block.duration);
    Event::block("block.playback.position", window, block, payload)
}

/// Reports that `invocation` is about to run. Call it before the command
/// changes anything.
///
/// `command` is the id of the command.
pub fn command_run(invocation: &Invocation, command: &'static str, cx: &App) {
    let mut payload = json!({
        "command": command,
        "source": invocation.source,
    });
    if !invocation.args.is_null() {
        payload["args"] = invocation.args.clone();
    }
    if !invocation.target.is_empty() {
        payload["target"] = json!(invocation.target);
    }
    tell(&Event::app("app.command_run", payload), cx);
}

/// Reports that a client connected to the socket. `client` is its number.
pub fn client_connected(client: u64, cx: &App) {
    let payload = json!({"client_id": client});
    tell(&Event::app("app.client_connected", payload), cx);
}

/// Reports that the client with the number `client` disconnected from the
/// socket.
pub fn client_left(client: u64, cx: &App) {
    tell(
        &Event::app("app.client_left", json!({"client_id": client})),
        cx,
    );
}

/// Tell that the user's presets of the equalizer changed.
fn presets_changed(cx: &mut App) {
    let names: Vec<&str> = OwnPresets::of(cx).iter().map(|(name, _)| name).collect();
    let changed = Event::app("app.equalizer.presets_changed", json!({"own": names}));
    tell(&changed, cx);
}

/// Each way player windows float on top, and the events of it starting
/// and stopping.
const FLOATS: [(FloatOnTop, [&str; 2]); 2] = [
    (
        FloatOnTop::Always,
        ["window.float_on_top.on", "window.float_on_top.off"],
    ),
    (
        FloatOnTop::WhilePlaying,
        [
            "window.float_on_top_while_playing.on",
            "window.float_on_top_while_playing.off",
        ],
    ),
];

/// Tell which settings changed, by key; the panels over the video that
/// showed or hid, and the ways of floating on top that started or stopped;
/// and which commands' keys changed.
fn settings_changed(cx: &mut App) {
    if !listened(cx) {
        return;
    }
    let settings = cx.global::<Settings>().clone();
    let Some(old) = cx.global_mut::<Events>().settings.replace(settings.clone()) else {
        return;
    };
    let keys = fields::changed(&old, &settings, &commands::settings::protocols(cx));
    if !keys.is_empty() {
        tell(
            &Event::app("app.settings.changed", json!({"keys": keys})),
            cx,
        );
    }
    let panels = seen::panels_switched(old.over_video, settings.over_video, &seen::APP_PANELS);
    let floats = FLOATS.into_iter().filter_map(|(mode, kinds)| {
        seen::switched(
            old.float_on_top == mode,
            settings.float_on_top == mode,
            kinds,
        )
    });
    let receiving = seen::switched(
        old.casting.receive,
        settings.casting.receive,
        ["cast.receiving.on", "cast.receiving.off"],
    );
    for kind in panels.into_iter().chain(floats).chain(receiving) {
        tell(&Event::app(kind, json!({})), cx);
    }
    let (old, new) = (Hotkeys::of(&old), Hotkeys::of(&settings));
    let commands: Vec<&str> = hotkeys::commands()
        .map(|spec| spec.id)
        .filter(|&id| old.keys(id) != new.keys(id))
        .collect();
    if !commands.is_empty() {
        tell(
            &Event::app("app.settings.keymap_changed", json!({"commands": commands})),
            cx,
        );
    }
}

#[cfg(test)]
#[path = "tests/events.rs"]
mod tests;
