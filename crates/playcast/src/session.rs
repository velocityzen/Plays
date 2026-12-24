//! What senders did, as the window shows it: who connected, the PIN shown
//! while one pairs, what it was told to play, and what it does with it;
//! and what else it was told, of the media and how to play it, which it
//! takes but doesn't do.
//! The receivers' and the player's threads change it, and each change
//! nudges the window to draw it again.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use airplay::receiver::{Heard, Start, Told};
use futures::channel::mpsc::UnboundedSender;
use peers::{Changes, Load, Pick, Subtitles};
use plist::Value;

use crate::loader::Playback;
use crate::screen::Screen;

/// What senders did.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Session {
    /// The connections open; or, on DLNA, which keeps none open, the
    /// subscriptions to its events.
    pub connections: usize,
    /// The PIN or code it shows, while a sender pairs.
    pub pin: Option<String>,
    /// The name the Plays pairing says it has, while it pairs.
    pub pairing: Option<String>,
    /// The sender in a session, as it says: its name and id; or its
    /// address, on DLNA and Google Cast, where it says neither.
    pub sender: Option<String>,
    /// What it was told to play, the first queued playing.
    pub queue: Vec<Item>,
    /// The rate it was told to play at.
    pub rate: f64,
    /// Whether it was told a rate since it was told what to play.
    pub rated: bool,
    /// What it does with what plays, as its player shows it.
    pub playback: Option<Playback>,
    /// How many players it started: what one shows is shown while it's
    /// the last.
    pub players: u64,
    /// What the last shows and plays.
    pub screen: Option<Shared>,
    /// What a Plays asked of how what it cast plays.
    pub taken: Option<Taken>,
    /// What another sender said of what it cast.
    pub given: Option<Given>,
}

/// What a sender said of what it cast, and the volume it set: taken and
/// shown, though PlayCast plays the sound as the media has it.
#[derive(Clone, PartialEq, Debug)]
pub struct Given {
    /// Its media type, and how it's cut up.
    pub kind: Option<String>,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// The URL of its cover, and where its subtitles are.
    pub cover: Option<String>,
    pub subtitles: Option<String>,
    /// 0 to 100.
    pub volume: u32,
    pub muted: bool,
    /// The volume of what it plays, where that has one of its own, and
    /// whether it's muted.
    pub stream: Option<(u32, bool)>,
}

impl Given {
    /// What was said, as the window says it, by what it is.
    pub fn said(&self) -> Vec<(&'static str, String)> {
        let stream = (self.stream).map(|(volume, muted)| loudness(volume, muted));
        [
            ("Type", &self.kind),
            ("Title", &self.title),
            ("Artist", &self.artist),
            ("Album", &self.album),
            ("Cover", &self.cover),
            ("Subtitles", &self.subtitles),
        ]
        .into_iter()
        .filter_map(|(what, said)| Some((what, said.clone()?)))
        .chain([("Volume", loudness(self.volume, self.muted))])
        .chain(stream.map(|stream| ("Stream volume", stream)))
        .collect()
    }
}

/// A volume of 0 to 100, as it's said.
fn loudness(volume: u32, muted: bool) -> String {
    match muted {
        true => format!("{volume}%, muted"),
        false => format!("{volume}%"),
    }
}

/// What a Plays asked of how what it cast plays: taken and shown, though
/// PlayCast plays the picture and the sound as the media has them.
#[derive(Clone, PartialEq, Debug)]
pub struct Taken {
    pub volume: f32,
    pub muted: bool,
    pub video: Pick,
    pub audio: Pick,
    pub subtitles: Option<Subtitles>,
    pub changes: Changes,
    /// How fast it was asked to play: 1 at its own speed.
    pub speed: f64,
    /// How many frames it was asked to step through: forward, and back.
    pub stepped: (u32, u32),
}

impl Taken {
    /// As `load` asks.
    pub fn of(load: &Load) -> Self {
        Self {
            volume: load.volume,
            muted: load.muted,
            video: load.video,
            audio: load.audio,
            subtitles: load.subtitles.clone(),
            changes: load.changes.clone(),
            speed: load.speed,
            stepped: (0, 0),
        }
    }

    /// Each, as the window says it, by what it is.
    pub fn said(&self) -> [(&'static str, String); 6] {
        let volume = (self.volume * 100.0).round() as u32;
        [
            ("Volume", loudness(volume, self.muted)),
            (
                "Tracks",
                format!("video {}, audio {}", picked(self.video), picked(self.audio)),
            ),
            (
                "Subtitles",
                self.subtitles.as_ref().map_or_else(|| "None".into(), shown),
            ),
            ("Changes", changed(&self.changes)),
            ("Speed", format!("×{}", self.speed)),
            ("Frame steps", stepped(self.stepped)),
        ]
    }
}

/// The frames stepped through, `(forward, back)`, as they're said.
fn stepped((forward, back): (u32, u32)) -> String {
    let said: Vec<String> = [(forward, "forward"), (back, "back")]
        .into_iter()
        .filter(|&(frames, _)| frames > 0)
        .map(|(frames, way)| format!("{frames} {way}"))
        .collect();
    match said.is_empty() {
        true => "None".into(),
        false => said.join(", "),
    }
}

/// A stream picked, as it's said.
fn picked(pick: Pick) -> String {
    match pick {
        Pick::Default => "default".into(),
        Pick::Off => "off".into(),
        Pick::Stream(index) => format!("stream {index}"),
    }
}

/// Subtitles to show, as they're said.
fn shown(subtitles: &Subtitles) -> String {
    let (mut said, forced) = match subtitles {
        Subtitles::Stream { index, forced } => (format!("stream {index}"), *forced),
        Subtitles::Captions { video, cea708 } => {
            let kind = if *cea708 { "CEA-708" } else { "CEA-608" };
            (format!("{kind} of video {video}"), false)
        }
        Subtitles::File {
            url,
            stream,
            forced,
            class,
            ..
        } => {
            let mut said = url.clone();
            if *stream > 0 {
                said.push_str(&format!(", stream {stream}"));
            }
            if let Some(class) = class {
                said.push_str(&format!(", class {class}"));
            }
            (said, *forced)
        }
    };
    if forced {
        said.push_str(", forced only");
    }
    said
}

/// What `changes` change, as it's said: each that isn't as the media has
/// it.
fn changed(changes: &Changes) -> String {
    let unchanged = Changes::default();
    let mut said = Vec::new();
    if changes.audio_delay != unchanged.audio_delay {
        said.push(format!("sound {:+} s", changes.audio_delay));
    }
    if changes.subtitle_delay != unchanged.subtitle_delay {
        said.push(format!("subtitles {:+} s", changes.subtitle_delay));
    }
    if changes.subtitle_speed != unchanged.subtitle_speed {
        said.push(format!("subtitles ×{}", changes.subtitle_speed));
    }
    if changes.mirrored {
        said.push("mirrored".into());
    }
    if changes.turns != unchanged.turns {
        said.push(format!("turned {}°", u32::from(changes.turns) * 90));
    }
    if let Some(aspect) = changes.aspect {
        said.push(format!("aspect {aspect}"));
    }
    if let Some(crop) = changes.crop {
        said.push(format!("cropped to {crop}"));
    }
    if !changes.own_curves {
        said.push("not by its own curves".into());
    }
    if !changes.tone_curve.is_empty() {
        said.push(format!("tone curve {}", changes.tone_curve));
    }
    if changes.deinterlace {
        said.push("deinterlaced".into());
    }
    if !changes.deblock.is_empty() {
        said.push(format!("deblocked {}", changes.deblock));
    }
    match said.is_empty() {
        true => "None".into(),
        false => said.join(", "),
    }
}

/// A player's screen, the same one while it's the same player's.
#[derive(Clone)]
pub struct Shared(pub Arc<Screen>);

impl PartialEq for Shared {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Screen")
    }
}

/// What it was told to play.
#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    /// The sender's id for it, on the queue.
    pub uuid: Option<String>,
    pub url: String,
    /// Where it was told to go in it: where to start, then where to seek.
    pub position: Start,
}

impl Session {
    /// What plays: the first queued.
    pub fn playing(&self) -> Option<&Item> {
        self.queue.first()
    }

    /// Show nothing playing: what a player started before shows isn't
    /// shown.
    pub fn stop(&mut self) {
        self.players += 1;
        self.playback = None;
        self.screen = None;
        self.queue.clear();
        self.rate = 0.0;
        self.rated = false;
        self.taken = None;
        self.given = None;
    }

    /// Take in what a receiver heard.
    pub fn heard(&mut self, heard: &Heard) {
        match heard {
            Heard::Connected => self.connections += 1,
            Heard::Closed => {
                self.connections = self.connections.saturating_sub(1);
                // A sender that gave up pairing leaves; one that paired
                // was let in.
                if self.connections == 0 {
                    self.pin = None;
                }
            }
            Heard::ShowPin(pin) => self.pin = Some(pin.clone()),
            Heard::Paired(_) => self.pin = None,
            Heard::Request(request) if request.method == "SETUP" => {
                let setup = request.dictionary();
                let said = |key: &str| setup.get(key).and_then(Value::as_string);
                if let Some(name) = said("name") {
                    self.sender = Some(match said("deviceID") {
                        Some(id) => format!("{name} ({id})"),
                        None => name.to_owned(),
                    });
                }
            }
            Heard::Told(told) => self.told(told),
            Heard::EventsClosed => self.sender = None,
            _ => {}
        }
    }

    fn told(&mut self, told: &Told) {
        match told {
            Told::Play { url, start, rate } => {
                self.queue = vec![Item {
                    uuid: None,
                    url: url.clone(),
                    position: *start,
                }];
                self.rate = *rate;
                self.rated = true;
            }
            Told::Queue { uuid, url, start } => {
                if self.queue.is_empty() {
                    self.rate = 0.0;
                    self.rated = false;
                }
                self.queue.push(Item {
                    uuid: Some(uuid.clone()),
                    url: url.clone(),
                    position: Start::Seconds(*start),
                });
            }
            Told::Unqueue { uuid } => {
                self.queue
                    .retain(|item| item.uuid.is_none() || item.uuid != *uuid);
            }
            Told::Rate(rate) => {
                self.rate = *rate;
                self.rated = true;
            }
            // Only the item playing goes anywhere.
            Told::Seek { item, to } => {
                if let Some(playing) = self.queue.first_mut()
                    && (item.is_none() || playing.uuid == *item)
                {
                    playing.position = Start::Seconds(*to);
                }
            }
            Told::Stop => {
                self.queue.clear();
                self.rate = 0.0;
                self.rated = false;
            }
            Told::Asked => {}
        }
    }
}

/// What the window shows, changed from other threads: each change nudges
/// it to draw again.
pub struct Shown<T> {
    value: Mutex<T>,
    nudge: UnboundedSender<()>,
}

impl<T: Clone> Shown<T> {
    pub fn new(value: T, nudge: UnboundedSender<()>) -> Arc<Self> {
        Arc::new(Self {
            value: Mutex::new(value),
            nudge,
        })
    }

    /// As it is now.
    pub fn get(&self) -> T {
        self.lock().clone()
    }

    /// Change it with `change`, and nudge the window.
    pub fn change<R>(&self, change: impl FnOnce(&mut T) -> R) -> R {
        let changed = change(&mut self.lock());
        // Gone once the window is.
        let _ = self.nudge.unbounded_send(());
        changed
    }

    fn lock(&self) -> MutexGuard<'_, T> {
        self.value.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
#[path = "tests/session.rs"]
mod tests;
