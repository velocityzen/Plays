//! Events: what changes in the app, its windows and their blocks, told to
//! whoever listens (`listen`), as the command line does through the
//! socket. Each is a JSON object, `{type, payload}`; the payload of one
//! about a window or a block has its `window_id` and `window_title`, and
//! `block_id` and `block_title`: each id with the title it shows.
//!
//! A listener hears the app's events (`Scope::App`: windows opening,
//! closing, renamed and coming to the front, outputs, devices, settings,
//! the panels shown over the video, keys, commands run, and the socket's
//! clients connecting and leaving), one window's (`Scope::Window`: its own,
//! its blocks' and how they play), or all of them. Where a file plays is
//! told as how far through it is, from 0 to 1, in seconds and by frame
//! (`playhead`). A block's position is told only to those who ask for it,
//! at most once a second. Readers ignore events and fields they don't
//! know, so later versions can add them.
//!
//! What changed is found by looking (`look`): at what the app, its windows
//! and blocks are like, against what the last look saw (`seen`), as
//! whatever changes tells of it (`crate::app::changes`): a command done, a
//! window, or a block's change record as it ticks. So each change is told
//! once, whatever made it: a command, a click, or the file itself, opening
//! or ending. Settings, which change where they're kept, are told as they
//! change. Nothing is looked at while no one listens, nor while nothing
//! changes. A block that plays tells where it is as it ticks (`moved`).
//! As the app quits (`quit`), each window still open is told closing, then
//! `app.quit`, which every listener hears, one window's too.
//!
//! A listener may set cues too (`cues`): a block reaching a time or a
//! frame, told to it alone, once, as the block ticks there.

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
use crate::hotkeys::{self, Hotkeys};
use crate::id::Id;
use crate::settings::{FloatOnTop, Settings, fields};

/// How often a block's position is told, at most, to those who ask.
pub const POSITION_EVERY: Duration = Duration::from_secs(1);

/// The kind of a cue's event, whose type is the cue's name.
pub const CUE: &str = "cue";

/// Something that changed: `{type, payload}`, as it goes out.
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
    /// Its type: its kind, or a cue's name.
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

    /// Whether a listener to `scope` hears it.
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

/// Whose events a listener hears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The app's: windows opening, closing, renamed and coming to the
    /// front; outputs, where the sound goes, devices to cast to, settings,
    /// keys, and commands run.
    App,
    /// One window's: its own, its blocks', and how they play.
    Window(Id),
    /// Everything.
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

/// Tell what settings change, and the keys with them, as they change.
pub fn register(cx: &mut App) {
    cx.observe_global::<Settings>(settings_changed).detach();
}

/// Hear `scope`'s events from now on, and, with `positions`, where each
/// block is, to start with and as it plays. Dropping what this hands back
/// stops them.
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

/// Hear `scope`'s events from now on, as `listen` does, sent to `sender`,
/// to which the cues it sets are told too (`cues::cue`).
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

/// How many listen, forgetting those who stopped: a test goes on once
/// what it runs on another thread does.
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

/// Look at the app, and tell what changed since it was last looked at.
///
/// Not while a window or a block is being updated: it reads every one, as
/// `api::run` runs a command.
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

/// The app quits: what changed since the last look is told, then each
/// window still open closing, its blocks first, as closing it would, then
/// `app.quit`, which every listener hears. The socket writes them out as it
/// quits (`socket::server`), as nothing else runs then.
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

/// For tests: how often the app was looked at for what changed.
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

/// Whether anyone listening asked where each block is.
pub fn positions_wanted(cx: &App) -> bool {
    cx.try_global::<Events>().is_some_and(|events| {
        (events.listening.iter())
            .any(|listening| listening.positions && !listening.sender.is_closed())
    })
}

/// The block `id` is at `position` as it ticks: told to those who asked,
/// as `positions` tells it, once it has opened, as the last look saw.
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

/// `invocation` is about to run, from where it came: told to the app's
/// listeners before anything it changes.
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

/// A client connected to the socket, numbered `client`: told to the
/// app's listeners.
pub fn client_connected(client: u64, cx: &App) {
    let payload = json!({"client_id": client});
    tell(&Event::app("app.client_connected", payload), cx);
}

/// The client numbered `client` went: told to the app's listeners.
pub fn client_left(client: u64, cx: &App) {
    tell(
        &Event::app("app.client_left", json!({"client_id": client})),
        cx,
    );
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
