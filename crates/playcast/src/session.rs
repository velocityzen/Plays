//! The state of the current session, which the window shows.
//!
//! The session contains the connected senders, the PIN during a pairing, the
//! media to play and the playback state. It also contains the information and
//! the commands that PlayCast accepts and shows but does not apply.
//!
//! The threads of the receiver and of the player change the session. After
//! each change, the window draws it again.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use airplay::receiver::{Heard, Start, Told};
use futures::channel::mpsc::UnboundedSender;
use peers::{Changes, Load, Loudness, Pick, Subtitles};
use plist::Value;

use crate::loader::Playback;
use crate::screen::Screen;

/// What the senders did, and what the device plays.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Session {
    /// The number of open connections. For DLNA, which keeps no connection
    /// open, it is the number of subscriptions to events.
    pub connections: usize,
    /// The PIN or code that the device shows while a sender pairs.
    pub pin: Option<String>,
    /// The name that a Plays gives while it pairs.
    pub pairing: Option<String>,
    /// The current sender.
    ///
    /// For AirPlay, it is the name with the id. For a Plays, it is the name
    /// with the version. For DLNA and Google Cast, it is the address, because
    /// the sender gives no name.
    pub sender: Option<String>,
    /// The items that the sender gave, in order. The first item is the one
    /// that plays.
    pub queue: Vec<Item>,
    /// The playback rate that the sender asked for. 1 is normal speed, and 0
    /// is a pause.
    pub rate: f64,
    /// Whether the sender set a rate since it gave the media.
    pub rated: bool,
    /// The state of the player, or `None` if nothing plays.
    pub playback: Option<Playback>,
    /// The number of the newest player. A player updates the session only
    /// while its own number is this one.
    pub players: u64,
    /// The pictures and the sound of the newest player.
    pub screen: Option<Shared>,
    /// The playback options that a Plays asked for.
    pub taken: Option<Taken>,
    /// The information that any other sender gave about its media.
    pub given: Option<Given>,
}

/// The information that a sender gave about its media, and the volume that it
/// set.
///
/// PlayCast shows the volume but does not apply it.
#[derive(Clone, PartialEq, Debug)]
pub struct Given {
    /// The media type and the type of the stream.
    pub kind: Option<String>,
    /// The title.
    pub title: Option<String>,
    /// The artist.
    pub artist: Option<String>,
    /// The album.
    pub album: Option<String>,
    /// The URL of the cover image.
    pub cover: Option<String>,
    /// The URLs of the subtitles, as one text.
    pub subtitles: Option<String>,
    /// The volume of the device, from 0 to 100.
    pub volume: u32,
    /// Whether the device is muted.
    pub muted: bool,
    /// The volume of the media from 0 to 100, and whether it is muted. `None`
    /// if the media has no volume of its own.
    pub stream: Option<(u32, bool)>,
}

impl Given {
    /// Returns the known values as rows for the window, each with a label and
    /// a text.
    pub fn rows(&self) -> Vec<(&'static str, String)> {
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

/// The playback options that a Plays asked for.
///
/// PlayCast shows these options but does not apply them.
#[derive(Clone, PartialEq, Debug)]
pub struct Taken {
    /// The volume, from 0 to 1.
    pub volume: f32,
    /// Whether the sound is muted.
    pub muted: bool,
    /// The selected video stream.
    pub video: Pick,
    /// The selected audio stream.
    pub audio: Pick,
    /// The selected subtitles, or `None` if they are off.
    pub subtitles: Option<Subtitles>,
    /// The changes to the picture and the sound.
    pub changes: Changes,
    /// The playback speed. 1 is normal speed.
    pub speed: f64,
    /// The number of single-frame steps that were asked for: forward, then
    /// back.
    pub stepped: (u32, u32),
}

impl Taken {
    /// Returns the options in `load`, the command that starts the media.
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

    /// Returns the options as rows for the window, each with a label and a
    /// text.
    pub fn rows(&self) -> [(&'static str, String); 6] {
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
    if !changes.colors.is_empty() {
        said.push(format!("read as {}", changes.colors));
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
    if !changes.deband.is_empty() {
        said.push(format!("debanded {}", changes.deband));
    }
    let effects = changes.effects;
    for (on, name) in [
        (effects.night_mode, "night mode"),
        (effects.dialogue_boost, "dialogue boost"),
        (effects.same_loudness, "same loudness"),
        (effects.skip_silence, "skip silence"),
    ] {
        if on {
            said.push(name.into());
        }
    }
    if effects.equalizer.on {
        let gains = effects.equalizer.bands.gains();
        let gains = gains.map(|gain| gain.to_string()).join(" ");
        said.push(format!("equalizer {gains}"));
    }
    if let Some(loudness) = changes.loudness {
        let Loudness { stream, lufs } = loudness;
        said.push(format!("stream {stream} at {lufs} LUFS"));
    }
    match said.is_empty() {
        true => "None".into(),
        false => said.join(", "),
    }
}

/// The screen of a player. Two values are equal if they are the same screen.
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

/// An item that a sender gave to play.
#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    /// The id that the sender gave the item in its queue, or `None` outside a
    /// queue.
    pub uuid: Option<String>,
    /// The URL of the media.
    pub url: String,
    /// The position that the sender asked for last. This is the start
    /// position, or the position of the last seek.
    pub position: Start,
}

impl Session {
    /// Returns the item that plays, which is the first one in the queue.
    pub fn playing(&self) -> Option<&Item> {
        self.queue.first()
    }

    /// Clears everything about the media. The current player cannot update the
    /// session after this.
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

    /// Updates the session with an event of the AirPlay receiver.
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
            // Its sender's name came first, with what set it up.
            Heard::Replaced => self.stop(),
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

/// A value that the window shows and that other threads change. The window
/// draws again after each change.
pub struct Shown<T> {
    value: Mutex<T>,
    nudge: UnboundedSender<()>,
}

impl<T: Clone> Shown<T> {
    /// Creates the value. `nudge` gets a message after each change.
    pub fn new(value: T, nudge: UnboundedSender<()>) -> Arc<Self> {
        Arc::new(Self {
            value: Mutex::new(value),
            nudge,
        })
    }

    /// Returns a copy of the current value.
    pub fn get(&self) -> T {
        self.lock().clone()
    }

    /// Changes the value with `change`, tells the window to draw, and returns
    /// the result of `change`.
    ///
    /// The value is locked while `change` runs, so `change` must not use this
    /// [`Shown`].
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
