//! A session on a zone.
//!
//! A session plays one URL after another, and reports the state of each. When
//! the session ends, the zone returns to Roon's own music. Commands to a zone
//! act on anything that it plays. For this reason, a session pauses, resumes
//! and seeks only while its own track plays there.
//!
//! The thread of the client passes on what the server says about the session.
//! The session has the state, and changes it when its owner asks for an event
//! or gives a command.

use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::mpsc::{RecvTimeoutError, TryRecvError};
use std::task::{Context, Poll, Waker, ready};
use std::time::Instant;

use futures_core::Stream;
use network::events::{Events, MAX_WAITING, Receiver, events};
use serde_json::{Value, json};

use crate::client::{ANSWER, Answer, Asker, Client, Listener};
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

/// What the client's thread passes on to a session.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Heard {
    /// Of the session itself.
    Session(Answer),
    Track(Track, Answer),
    /// The outputs of its zone, as they are now.
    Outputs(Vec<Output>),
}

/// How far a session is.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Stage {
    /// Begun, as the server names it.
    On(String),
    /// Over here; begun there still, where the server hasn't ended it.
    Over(Option<String>),
}

/// What a session has heard and given.
struct Kept {
    stage: Stage,
    /// The last track given to play now, or gone on to.
    status: Option<Status>,
    /// The track it goes on to.
    next: Option<Track>,
    /// How many tracks were given.
    given: Track,
    outputs: Vec<Output>,
    /// What's yet to be told.
    news: VecDeque<Event>,
}

impl Kept {
    /// Of a session that the server names `session`.
    fn new(session: String) -> Self {
        Self {
            stage: Stage::On(session),
            status: None,
            next: None,
            given: 0,
            outputs: Vec::new(),
            news: VecDeque::new(),
        }
    }

    /// The session as the server names it, while it's on.
    fn on(&self) -> Result<&str> {
        match &self.stage {
            Stage::On(session) => Ok(session),
            Stage::Over(_) => Err(Error::Ended),
        }
    }

    /// Over, for the server to be told so where it isn't: what it names it.
    fn over(&mut self) -> Option<String> {
        match std::mem::replace(&mut self.stage, Stage::Over(None)) {
            Stage::On(session) => Some(session),
            Stage::Over(session) => session,
        }
    }

    /// It ended, for this reason: told once, unless it was ended here.
    fn end(&mut self, why: Ended) {
        if matches!(self.stage, Stage::On(_)) {
            log::info!("roon: the session ended: {why:?}");
            self.news.push_back(Event::Ended(why));
        }
        self.stage = Stage::Over(self.over());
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

    fn take(&mut self, heard: Heard) {
        match heard {
            Heard::Session(answer) if answer.last => {
                self.end(match answer.name.as_str() {
                    "SessionEnded" => Ended::Stopped,
                    _ => Ended::Gone,
                });
                // So it is there.
                self.stage = Stage::Over(None);
            }
            Heard::Session(_) => {}
            Heard::Track(track, answer) => self.track(track, &answer),
            Heard::Outputs(outputs) => self.outputs = outputs,
        }
    }

    /// Take what the server says of `track`.
    fn track(&mut self, track: Track, answer: &Answer) {
        if self.next == Some(track) {
            match answer.name.as_str() {
                "Playing" => self.go_on(track),
                // Not taken: it ends with what it plays.
                _ if answer.last => self.next = None,
                _ => {}
            }
        }
        let next = self.next;
        let Some(status) = self.status.as_mut().filter(|status| status.track == track) else {
            return;
        };
        let before = *status;
        match answer.name.as_str() {
            "Playing" | "Unpaused" => {
                if status.state == State::Paused {
                    // From where it was, till it says.
                    status.at = Some(answer.at);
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
                    status.at = Some(answer.at);
                }
            }
            "OnToNext" if next.is_some() => {
                if let Some(next) = next {
                    self.go_on(next);
                }
            }
            "EndedNaturally" | "OnToNext" => {
                status.state = State::Ended;
                status.position = status.length.unwrap_or(status.position);
                status.at = None;
            }
            "ZoneLost" | "SessionNotFound" => return self.end(Ended::Gone),
            // Cleared by something other than what was given since, which
            // it would be of no more.
            "StoppedUser" | "Cleared" => return self.end(Ended::Stopped),
            // `MediaError`, or it wasn't taken.
            _ if answer.last => status.state = State::Failed,
            _ => {}
        }
        if let Some(status) = self.status
            && status != before
            && matches!(self.stage, Stage::On(_))
        {
            // The oldest are of the least use.
            if self.news.len() >= MAX_WAITING {
                self.news.pop_front();
            }
            self.news.push_back(Event::Status(status));
        }
    }
}

/// A session on a zone. The session ends when this value is dropped.
///
/// A session is a [`Stream`] of its [events](Event). It takes in what the
/// server said only when you ask for an event or give a command, so ask for
/// events regularly. A session that you do not ask for a long time ends.
pub struct Session {
    client: Client,
    zone: String,
    /// What the client's thread passes on what it hears of a track by.
    passes: Events<Heard>,
    heard: Receiver<Heard>,
    kept: Kept,
}

/// What the server names the session that it began, if it says so in `heard`.
fn began(heard: &Heard) -> Option<String> {
    match heard {
        Heard::Session(answer) => answer.began(),
        Heard::Track(..) | Heard::Outputs(_) => None,
    }
}

impl Session {
    pub(crate) fn begin(client: Client, zone: &str) -> Result<Self> {
        let (passes, mut heard) = events();
        let until = client.clock().now() + ANSWER;
        let asked = json!({
            "zone_id": zone,
            "display_name": client.name(),
            "icon_url": "",
            "controls": {"is_previous_allowed": false, "is_next_allowed": false},
        });
        let listener = Listener::new(zone, passes.clone());
        client.ask(BEGIN, asked, Asker::Session(listener))?;
        let mut outputs = Vec::new();
        let why = loop {
            match heard.recv_until(until, client.clock()) {
                Ok(said) if let Some(session) = began(&said) => {
                    let mut kept = Kept::new(session);
                    kept.outputs = outputs;
                    return Ok(Self {
                        client,
                        zone: zone.to_owned(),
                        passes,
                        heard,
                        kept,
                    });
                }
                Ok(Heard::Session(answer)) if answer.last => {
                    break Error::Refused {
                        request: BEGIN.to_owned(),
                        said: answer.name,
                    };
                }
                Ok(Heard::Outputs(now)) => outputs = now,
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => break Error::Timeout(BEGIN.to_owned()),
                Err(RecvTimeoutError::Disconnected) => break Error::Unreachable,
            }
        };
        // One that began just now is ended, as nobody has it. The client's
        // thread ends one that begins from here on.
        heard.close();
        while let Ok(said) = heard.try_recv() {
            if let Some(session) = began(&said) {
                client.ask(END, json!({"session_id": session}), Asker::None)?;
            }
        }
        Err(why)
    }

    /// Returns the next event, or `None` if there is none now. This does not
    /// wait for one.
    ///
    /// The session as a [`Stream`] gives the same events, and wakes a task when
    /// there is another.
    pub fn hear(&mut self) -> Option<Event> {
        match self.poll_event(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(event) => event,
            Poll::Pending => None,
        }
    }

    fn poll_event(&mut self, context: &mut Context<'_>) -> Poll<Option<Event>> {
        loop {
            if let Some(event) = self.kept.news.pop_front() {
                return Poll::Ready(Some(event));
            }
            if matches!(self.kept.stage, Stage::Over(_)) {
                return Poll::Ready(None);
            }
            match ready!(Pin::new(&mut self.heard).poll_next(context)) {
                Some(heard) => self.kept.take(heard),
                None => self.kept.end(Ended::Gone),
            }
        }
    }

    /// Take in all that the server said by now.
    fn catch_up(&mut self) {
        loop {
            match self.heard.try_recv() {
                Ok(heard) => self.kept.take(heard),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => return self.kept.end(Ended::Gone),
            }
        }
    }

    /// Have the server play `media` in `slot`, from `start` seconds.
    fn give(&mut self, media: &Media, slot: &str, start: f64) -> Result<Track> {
        let session = self.kept.on()?.to_owned();
        self.kept.given += 1;
        let track = self.kept.given;
        if slot == "queue" {
            self.kept.next = Some(track);
        } else {
            self.kept.go_on(track);
            if let Some(status) = &mut self.kept.status {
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
        let asker = Asker::Track(self.passes.clone(), track);
        self.client.ask(PLAY, asked, asker)?;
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
    pub fn play(&mut self, media: &Media, start: f64) -> Result<Track> {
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
    pub fn set_next(&mut self, next: Option<&Media>) -> Result<Option<Track>> {
        self.catch_up();
        let session = self.kept.on()?.to_owned();
        if self.kept.next.take().is_some() {
            let asked = json!({"session_id": session, "slots": ["queue"]});
            self.client.request(CLEAR, asked, "Success")?;
        }
        next.map(|next| self.give(next, "queue", 0.0)).transpose()
    }

    /// Whether our track plays on the zone, or is paused there, as one of
    /// `states`: else it isn't told anything, as it would do it to Roon's
    /// own music.
    fn is_ours(&mut self, states: &[State]) -> Result<bool> {
        self.catch_up();
        self.kept.on()?;
        let status = self.kept.status;
        Ok(status.is_some_and(|status| states.contains(&status.state)))
    }

    fn control(&mut self, control: &str, when: State) -> Result<bool> {
        if !self.is_ours(&[when])? {
            return Ok(false);
        }
        let asked = json!({"zone_or_output_id": self.zone, "control": control});
        (self.client.request(CONTROL, asked, "Success")).map(|()| true)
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
    pub fn pause(&mut self) -> Result<bool> {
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
    pub fn resume(&mut self) -> Result<bool> {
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
    pub fn seek(&mut self, position: f64) -> Result<bool> {
        if !self.is_ours(&[State::Playing, State::Paused])? {
            return Ok(false);
        }
        let position = position.max(0.0).floor();
        let asked = json!({
            "zone_or_output_id": self.zone,
            "how": "absolute",
            "seconds": number(position),
        });
        self.client.request(SEEK, asked, "Success")?;
        // What it said till it answered was of before.
        self.catch_up();
        if let Some(status) = &mut self.kept.status {
            status.position = position;
            status.at = None;
        }
        Ok(true)
    }

    /// Returns the progress of the current track, as of the last event or
    /// command. Returns `None` if the session has not played a track.
    pub fn status(&self) -> Option<Status> {
        self.kept.status
    }

    /// Returns the outputs of the zone, with their volume, as of the last event
    /// or command.
    pub fn outputs(&self) -> &[Output] {
        &self.kept.outputs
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
    pub fn set_volume(&mut self, output: &str, value: f64) -> Result<()> {
        let asked = json!({"output_id": output, "how": "absolute", "value": number(value)});
        self.turn(VOLUME, asked)
    }

    /// Mutes or unmutes the output with the id `output`.
    ///
    /// # Errors
    ///
    /// Returns an error if the session is over, or if the server cannot be
    /// reached or refuses.
    pub fn set_muted(&mut self, output: &str, muted: bool) -> Result<()> {
        let how = if muted { "mute" } else { "unmute" };
        self.turn(MUTE, json!({"output_id": output, "how": how}))
    }

    fn turn(&mut self, request: &'static str, asked: Value) -> Result<()> {
        self.catch_up();
        self.kept.on()?;
        self.client.request(request, asked, "Success")
    }

    /// The session here over: what the server is to be told to end, if it
    /// hasn't.
    fn over(&mut self) -> Option<Value> {
        self.catch_up();
        let session = self.kept.over()?;
        Some(json!({"session_id": session}))
    }

    /// Stops playback and ends the session, then waits for the server to
    /// confirm.
    ///
    /// To end a session without the wait, drop it.
    pub fn stop(mut self) {
        let Some(session) = self.over() else {
            return;
        };
        let ended = self.client.request(END, session, "SessionEnded");
        if let Err(err) = ended {
            log::debug!("roon: ending the session: {err}");
        }
    }
}

impl Stream for Session {
    type Item = Event;

    fn poll_next(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Event>> {
        self.get_mut().poll_event(context)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(session) = self.over() {
            let _ = self.client.ask(END, session, Asker::None);
        }
    }
}

#[cfg(test)]
#[path = "tests/session_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/session.rs"]
mod tests;
