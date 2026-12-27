//! A session on a zone.
//!
//! A session plays one URL after another, and reports the state of each. When
//! the session ends, the zone returns to Roon's own music. Commands to a zone
//! act on anything that it plays. For this reason, a session pauses, resumes
//! and seeks only while its own track plays there.

use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use network::clock;
use network::events::{Events, Receiver};
use network::lock;
use serde_json::{Value, json};

use crate::client::{ANSWER, Answer, Asker, Client};
use crate::error::{Error, Result};
use crate::zones::Output;

const BEGIN: &str = "com.roonlabs.audioinput:1/begin_session";
pub(crate) const END: &str = "com.roonlabs.audioinput:1/end_session";
const PLAY: &str = "com.roonlabs.audioinput:1/play";
const CLEAR: &str = "com.roonlabs.audioinput:1/clear";
const CONTROL: &str = "com.roonlabs.transport:2/control";
const SEEK: &str = "com.roonlabs.transport:2/seek";
const VOLUME: &str = "com.roonlabs.transport:2/change_volume";
const MUTE: &str = "com.roonlabs.transport:2/mute";

/// The number of a track. Each track that a session is given has its own
/// number.
pub type Track = u64;

/// A track to play, and the text that Roon shows for it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Media {
    /// The address of the audio, which the server fetches. The response must
    /// have a `Content-Length` header.
    pub url: String,
    /// The title of the track.
    pub title: String,
    /// The artist of the track.
    pub artist: Option<String>,
    /// The album that the track is on.
    pub album: Option<String>,
    /// The address of the cover image. The server fetches it, and so do the
    /// Roon apps on other devices.
    pub cover: Option<String>,
}

impl Media {
    /// What Roon shows of it.
    fn info(&self) -> Value {
        let artist = self.artist.as_deref().unwrap_or_default();
        let album = self.album.as_deref().unwrap_or_default();
        let one = match artist {
            "" => self.title.clone(),
            artist => format!("{} - {artist}", self.title),
        };
        let mut info = json!({
            "is_seek_allowed": true,
            "is_pause_allowed": true,
            "one_line": {"line1": one},
            "two_line": {"line1": self.title, "line2": artist},
            "three_line": {"line1": self.title, "line2": artist, "line3": album},
        });
        if let Some(cover) = &self.cover {
            info["image_url"] = cover.as_str().into();
        }
        info
    }
}

/// `value` as Roon's own apps write it: a whole one with no point.
fn number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        (value as i64).into()
    } else {
        value.into()
    }
}

/// The state of a track.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// The server has the track, but does not play it yet.
    Loading,
    /// The track is playing.
    Playing,
    /// The track is paused.
    Paused,
    /// The track played to its end.
    Ended,
    /// The server cannot play the track.
    Failed,
}

/// The progress of the current track.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Status {
    /// The number of the track.
    pub track: Track,
    /// The state of the track.
    pub state: State,
    /// The position in seconds. This is the last position that the server
    /// reported, or the target of the last seek.
    pub position: f64,
    /// The time when the server reported the position. It is `None` until the
    /// server reports one.
    pub at: Option<Instant>,
    /// The duration in seconds. It is `None` until the server reports it.
    pub length: Option<f64>,
}

/// A change that a session reports.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Event {
    /// The state or the position of the current track changed.
    Status(Status),
    /// The session is over. This is the last event.
    Ended(Ended),
}

/// The reason that a session is over.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ended {
    /// The server or the zone is not available anymore.
    Gone,
    /// The user stopped the session in Roon, or played something else on the
    /// zone.
    Stopped,
}

/// How far a session is.
enum Stage {
    /// Asked for: who waits for it is told how that went.
    Beginning(clock::Sender<Result<()>>),
    /// Begun, as the server names it.
    On(String),
    /// Over here; begun there still, where the server hasn't ended it.
    Over(Option<String>),
}

struct Kept {
    stage: Stage,
    /// The last track given to play now, or gone on to.
    status: Option<Status>,
    /// The track it goes on to.
    next: Option<Track>,
    /// How many tracks were given.
    given: Track,
}

/// What a session heard, which the client's reading thread tells it.
pub(crate) struct Heard {
    kept: Mutex<Kept>,
    events: Events<Event>,
}

impl Kept {
    /// Over, for the server to be told so where it isn't.
    fn over(&mut self) {
        let session = match &mut self.stage {
            Stage::On(session) => Some(std::mem::take(session)),
            Stage::Over(session) => session.take(),
            Stage::Beginning(_) => None,
        };
        self.stage = Stage::Over(session);
    }

    /// The session as the server names it, while it's on.
    fn on(&self) -> Result<&str> {
        match &self.stage {
            Stage::On(session) => Ok(session),
            Stage::Beginning(_) | Stage::Over(_) => Err(Error::Ended),
        }
    }

    /// Go on to `track`, which it was given to play next.
    fn go_on(&mut self, track: Track) {
        self.next = None;
        self.status = Some(Status {
            track,
            state: State::Loading,
            position: 0.0,
            at: None,
            length: None,
        });
    }
}

impl Heard {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        lock(&self.kept)
    }

    /// It's over, for this reason: told once, unless it was ended here.
    fn end(&self, kept: &mut Kept, why: Ended) {
        if matches!(kept.stage, Stage::On(_)) {
            log::info!("roon: the session ended: {why:?}");
            self.events.last(Event::Ended(why));
        }
        kept.over();
    }

    /// The server is gone.
    pub(crate) fn gone(&self) {
        let mut kept = self.kept();
        self.end(&mut kept, Ended::Gone);
        kept.stage = Stage::Over(None);
    }

    /// Take what the server says of the session. Its name there, where
    /// it's begun but nobody waits for it any more, so it's to be ended.
    pub(crate) fn session(&self, answer: &Answer) -> Option<String> {
        let mut kept = self.kept();
        if answer.name == "SessionBegan" {
            let session = answer.body["session_id"].as_str()?.to_owned();
            if let Stage::Beginning(waits) = &kept.stage
                && waits.send(Ok(())).is_ok()
            {
                kept.stage = Stage::On(session);
                return None;
            }
            return Some(session);
        }
        if !answer.last {
            return None;
        }
        if let Stage::Beginning(waits) = &kept.stage {
            let _ = waits.send(Err(Error::Refused {
                request: BEGIN.to_owned(),
                said: answer.name.clone(),
            }));
        }
        let why = match answer.name.as_str() {
            "SessionEnded" => Ended::Stopped,
            _ => Ended::Gone,
        };
        self.end(&mut kept, why);
        kept.stage = Stage::Over(None);
        None
    }

    /// Take what the server says of `track`, at `now`.
    pub(crate) fn track(&self, track: Track, answer: &Answer, now: Instant) {
        let mut kept = self.kept();
        if kept.next == Some(track) {
            match answer.name.as_str() {
                "Playing" => kept.go_on(track),
                // Not taken: it ends with what it plays.
                _ if answer.last => kept.next = None,
                _ => {}
            }
        }
        let next = kept.next;
        let Some(status) = kept.status.as_mut().filter(|status| status.track == track) else {
            return;
        };
        let before = *status;
        match answer.name.as_str() {
            "Playing" | "Unpaused" => {
                if status.state == State::Paused {
                    // From where it was, till it says.
                    status.at = Some(now);
                }
                status.state = State::Playing;
                let length = answer.body["length_ms"].as_f64().filter(|ms| *ms > 0.0);
                status.length = length.map(|ms| ms / 1000.0).or(status.length);
            }
            "Paused" => status.state = State::Paused,
            // One said while it's loading is of the track before.
            "Time" if status.state != State::Loading => {
                if let Some(ms) = answer.body["seek_position_ms"].as_f64() {
                    status.position = ms / 1000.0;
                    status.at = Some(now);
                }
            }
            "OnToNext" if next.is_some() => {
                if let Some(next) = next {
                    kept.go_on(next);
                }
            }
            "EndedNaturally" | "OnToNext" => {
                status.state = State::Ended;
                status.position = status.length.unwrap_or(status.position);
                status.at = None;
            }
            "ZoneLost" | "SessionNotFound" => return self.end(&mut kept, Ended::Gone),
            // Cleared by something other than what was given since, which
            // it would be of no more.
            "StoppedUser" | "Cleared" => return self.end(&mut kept, Ended::Stopped),
            // `MediaError`, or it wasn't taken.
            _ if answer.last => status.state = State::Failed,
            _ => {}
        }
        if let Some(status) = kept.status
            && status != before
            && matches!(kept.stage, Stage::On(_))
        {
            self.events.send(Event::Status(status));
        }
    }
}

/// A session on a zone. The session ends when this value is dropped.
pub struct Session {
    client: Client,
    zone: String,
    heard: Arc<Heard>,
}

impl Session {
    pub(crate) fn begin(client: Client, zone: &str) -> Result<(Self, Receiver<Event>)> {
        let (waits, begun) = clock::channel(&client.inner().clock);
        let (events, receiver) = network::events::events();
        let heard = Arc::new(Heard {
            kept: Mutex::new(Kept {
                stage: Stage::Beginning(waits),
                status: None,
                next: None,
                given: 0,
            }),
            events,
        });
        let session = Self {
            client,
            zone: zone.to_owned(),
            heard: Arc::clone(&heard),
        };
        let asked = json!({
            "zone_id": zone,
            "display_name": session.client.name(),
            "icon_url": "",
            "controls": {"is_previous_allowed": false, "is_next_allowed": false},
        });
        let inner = session.client.inner();
        inner.ask(BEGIN, asked, Asker::Session(heard))?;
        match begun.recv_within(ANSWER) {
            Ok(begun) => begun?,
            Err(RecvTimeoutError::Timeout) => return Err(Error::Timeout(BEGIN.to_owned())),
            Err(RecvTimeoutError::Disconnected) => return Err(Error::Unreachable),
        }
        Ok((session, receiver))
    }

    /// Have the server play `media` in `slot`, from `start` seconds.
    fn give(&self, media: &Media, slot: &str, start: f64) -> Result<Track> {
        let (track, asked) = {
            let mut kept = self.heard.kept();
            let session = kept.on()?.to_owned();
            kept.given += 1;
            let track = kept.given;
            if slot == "queue" {
                kept.next = Some(track);
            } else {
                kept.go_on(track);
                if let Some(status) = &mut kept.status {
                    status.position = start;
                }
            }
            let mut asked = json!({
                "session_id": session,
                "track_id": track.to_string(),
                "type": "track",
                "slot": slot,
                "media_url": media.url,
                "info": media.info(),
            });
            if start > 0.0 {
                asked["seek_position_ms"] = ((start * 1000.0).round() as u64).into();
            }
            (track, asked)
        };
        let asker = Asker::Track(Arc::clone(&self.heard), track);
        self.client.inner().ask(PLAY, asked, asker)?;
        Ok(track)
    }

    /// Plays `media`, starting at `start` seconds.
    ///
    /// It replaces the current track, and removes the track that was set with
    /// [`set_next`](Self::set_next). Returns the number of the new track. The
    /// session reports the progress as events.
    ///
    /// # Errors
    ///
    /// Returns an error if the session is over, or if the server cannot be
    /// reached or refuses.
    pub fn play(&self, media: &Media, start: f64) -> Result<Track> {
        self.set_next(None)?;
        self.give(media, "play", start)
    }

    /// Sets the track that plays after the current one.
    ///
    /// The server starts to fetch it immediately. Pass `None` to remove the
    /// track that was set before. Returns the number of the new track.
    ///
    /// # Errors
    ///
    /// Returns an error if the session is over, or if the server cannot be
    /// reached or refuses.
    pub fn set_next(&self, next: Option<&Media>) -> Result<Option<Track>> {
        let cleared = {
            let mut kept = self.heard.kept();
            let session = kept.on()?.to_owned();
            kept.next.take().map(|_| session)
        };
        if let Some(session) = cleared {
            let asked = json!({"session_id": session, "slots": ["queue"]});
            self.client.inner().request(CLEAR, asked, "Success")?;
        }
        next.map(|next| self.give(next, "queue", 0.0)).transpose()
    }

    /// Whether our track plays on the zone, or is paused there, as one of
    /// `states`: else it isn't told anything, as it would do it to Roon's
    /// own music.
    fn is_ours(&self, states: &[State]) -> Result<bool> {
        let kept = self.heard.kept();
        kept.on()?;
        Ok(kept
            .status
            .is_some_and(|status| states.contains(&status.state)))
    }

    fn control(&self, control: &str, when: State) -> Result<bool> {
        if !self.is_ours(&[when])? {
            return Ok(false);
        }
        let asked = json!({"zone_or_output_id": self.zone, "control": control});
        (self.client.inner().request(CONTROL, asked, "Success")).map(|()| true)
    }

    /// Pauses the current track.
    ///
    /// Returns `false`, and does nothing, if no track of this session is
    /// playing.
    ///
    /// # Errors
    ///
    /// Returns an error if the session is over, or if the server cannot be
    /// reached or refuses.
    pub fn pause(&self) -> Result<bool> {
        self.control("pause", State::Playing)
    }

    /// Resumes the current track.
    ///
    /// Returns `false`, and does nothing, if no track of this session is
    /// paused.
    ///
    /// # Errors
    ///
    /// Returns an error if the session is over, or if the server cannot be
    /// reached or refuses.
    pub fn resume(&self) -> Result<bool> {
        self.control("play", State::Paused)
    }

    /// Moves to `position`, in seconds. The value is rounded down to a whole
    /// second.
    ///
    /// Returns `false`, and does nothing, if no track of this session is
    /// playing or paused.
    ///
    /// # Errors
    ///
    /// Returns an error if the session is over, or if the server cannot be
    /// reached or refuses.
    pub fn seek(&self, position: f64) -> Result<bool> {
        if !self.is_ours(&[State::Playing, State::Paused])? {
            return Ok(false);
        }
        let position = position.max(0.0).floor();
        let asked = json!({
            "zone_or_output_id": self.zone,
            "how": "absolute",
            "seconds": number(position),
        });
        self.client.inner().request(SEEK, asked, "Success")?;
        // What it said till it answered was of before.
        if let Some(status) = &mut self.heard.kept().status {
            status.position = position;
            status.at = None;
        }
        Ok(true)
    }

    /// Returns the progress of the current track, or `None` if the session has
    /// not played a track.
    pub fn status(&self) -> Option<Status> {
        self.heard.kept().status
    }

    /// Returns the outputs of the zone, with their current volume.
    pub fn outputs(&self) -> Vec<Output> {
        let zone = self.client.inner().zone(&self.zone);
        zone.map(|zone| zone.outputs).unwrap_or_default()
    }

    /// Sets the volume of the output with the id `output`.
    ///
    /// The `value` is on the [`Scale`](crate::Scale) of that output. The
    /// server reports the new volume a moment later.
    ///
    /// # Errors
    ///
    /// Returns an error if the session is over, or if the server cannot be
    /// reached or refuses.
    pub fn set_volume(&self, output: &str, value: f64) -> Result<()> {
        self.heard.kept().on()?;
        let asked = json!({"output_id": output, "how": "absolute", "value": number(value)});
        self.client.inner().request(VOLUME, asked, "Success")
    }

    /// Mutes or unmutes the output with the id `output`.
    ///
    /// # Errors
    ///
    /// Returns an error if the session is over, or if the server cannot be
    /// reached or refuses.
    pub fn set_muted(&self, output: &str, muted: bool) -> Result<()> {
        self.heard.kept().on()?;
        let how = if muted { "mute" } else { "unmute" };
        let asked = json!({"output_id": output, "how": how});
        self.client.inner().request(MUTE, asked, "Success")
    }

    /// The session here over: what the server is to be told to end, if it
    /// hasn't.
    fn over(&self) -> Option<Value> {
        let mut kept = self.heard.kept();
        kept.over();
        match &mut kept.stage {
            Stage::Over(session) => (session.take()).map(|id| json!({"session_id": id})),
            Stage::Beginning(_) | Stage::On(_) => None,
        }
    }

    /// Stops playback and ends the session, then waits for the server to
    /// confirm.
    ///
    /// To end a session without the wait, drop it.
    pub fn stop(self) {
        let Some(session) = self.over() else {
            return;
        };
        let ended = self.client.inner().request(END, session, "SessionEnded");
        if let Err(err) = ended {
            log::debug!("roon: ending the session: {err}");
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(session) = self.over() {
            let _ = self.client.inner().ask(END, session, Asker::None);
        }
    }
}

#[cfg(test)]
#[path = "tests/session_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/session.rs"]
mod tests;
