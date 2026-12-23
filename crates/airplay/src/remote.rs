//! What a speaker asks of the sender: by its own buttons, a HomePod's
//! touch, Siri, or an Apple TV's remote while it takes sound. An AirPlay 2
//! receiver asks as MediaRemote does, on the session's event connection:
//! `POST /command` of `sendMediaRemoteCommand`, which names the command by
//! a four-letter code, by its number, or both (`Command::of_media_remote`).
//! Others ask by DACP (Digital Audio Control Protocol, iTunes' remote
//! control): each RTSP request names the sender's remote control
//! (`DACP-ID`) and the stream's token (`Active-Remote`); the sender
//! advertises `_dacp._tcp` as `iTunes_Ctrl_<DACP-ID>`, where the speaker
//! finds it, and the speaker asks by HTTP, `GET /ctrl-int/1/<command>`,
//! with the token, which says whose speaker asks (`Remote`).

use std::collections::HashMap;
use std::fmt;
use std::io::{self, Write};
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use network::clock::Clock;
use network::events::Events;
use network::http::{Deadline, Reader};
use network::listening::{Connections, Limits, Listening, Taken};
use network::lock;
use network::mdns::Service;
use plist::{Dictionary, Value};

use crate::audio::volume_from_db;
use crate::session::Event;

/// What a speaker asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Play if paused, else pause.
    PlayPause,
    Play,
    Pause,
    Stop,
    /// The next item, or the one before.
    Next,
    Previous,
    /// Go fast forward, or back, till `Resume`.
    FastForward,
    Rewind,
    /// Play on at the normal speed, after `FastForward` or `Rewind`.
    Resume,
    VolumeUp,
    VolumeDown,
    MuteToggle,
    /// Go to this far in.
    Seek(Duration),
    /// Go on, or back, this far from where it is.
    SkipForward(Duration),
    SkipBack(Duration),
}

/// The longest a seek or a skip is taken to be: past it, a number is no
/// real one (about 115 days).
const MOST_SECONDS: f64 = 1e7;

impl Command {
    /// What a MediaRemote command asks, of its `value`, as `paus`, else of
    /// its number, `modernMediaRemoteCommand`; a seek or a skip by what its
    /// `params` say. None for what's no command it takes.
    pub fn of_media_remote(command: &Dictionary) -> Option<Self> {
        let params = command.get("params").and_then(Value::as_dictionary);
        let seconds = |key: &str| {
            let seconds = params?.get(key).and_then(number)?;
            let seconds = Some(seconds).filter(|seconds| (0.0..MOST_SECONDS).contains(seconds))?;
            Some(Duration::from_secs_f64(seconds))
        };
        let skip = || seconds("kMRMediaRemoteOptionSkipInterval").filter(|by| !by.is_zero());
        let code = command.get("value").and_then(Value::as_string);
        let numbered = command.get("modernMediaRemoteCommand").and_then(|named| {
            named
                .as_string()
                .and_then(|text| text.trim().parse().ok())
                .or_else(|| named.as_unsigned_integer())
        });
        Some(match (code, numbered) {
            (Some("play"), _) | (None, Some(0)) => Self::Play,
            (Some("paus"), _) | (None, Some(1)) => Self::Pause,
            (Some("plps"), _) | (None, Some(2)) => Self::PlayPause,
            (Some("stop"), _) | (None, Some(3)) => Self::Stop,
            (Some("nitm"), _) | (None, Some(4)) => Self::Next,
            (Some("pitm"), _) | (None, Some(5)) => Self::Previous,
            (Some("bffd"), _) | (None, Some(8)) => Self::FastForward,
            (Some("brwd"), _) | (None, Some(10)) => Self::Rewind,
            (Some("plrs"), _) | (None, Some(9 | 11)) => Self::Resume,
            (Some("skpf"), _) | (None, Some(17)) => Self::SkipForward(skip()?),
            (Some("skpb"), _) | (None, Some(18)) => Self::SkipBack(skip()?),
            (Some("spos"), _) | (None, Some(24)) => {
                Self::Seek(seconds("kMRMediaRemoteOptionPlaybackPosition")?)
            }
            (Some("vlup"), _) => Self::VolumeUp,
            (Some("vldn"), _) => Self::VolumeDown,
            _ => return None,
        })
    }

    /// What a DACP request for `path` asks: as `/ctrl-int/1/playpause`.
    /// None for what's no command.
    pub fn of_dacp(path: &str) -> Option<Self> {
        let asked = path.strip_prefix("/ctrl-int/1/")?;
        let (name, query) = asked.split_once('?').unwrap_or((asked, ""));
        Some(match name {
            "playpause" => Self::PlayPause,
            "play" => Self::Play,
            "pause" | "discrete-pause" => Self::Pause,
            "stop" => Self::Stop,
            "nextitem" => Self::Next,
            "previtem" => Self::Previous,
            "beginff" => Self::FastForward,
            "beginrew" => Self::Rewind,
            "playresume" => Self::Resume,
            "volumeup" => Self::VolumeUp,
            "volumedown" => Self::VolumeDown,
            "mutetoggle" => Self::MuteToggle,
            "setproperty" => {
                let millis = query
                    .split('&')
                    .find_map(|pair| pair.strip_prefix("dacp.playingtime="))?;
                Self::Seek(Duration::from_millis(millis.parse().ok()?))
            }
            _ => return None,
        })
    }
}

impl Event {
    /// What a MediaRemote command tells the session: what it asks for, or,
    /// of `dvlc`, the volume the receiver was set to.
    pub(crate) fn of_media_remote(command: &Dictionary) -> Option<Self> {
        if command.get("value").and_then(Value::as_string) != Some("dvlc") {
            return Command::of_media_remote(command).map(Self::Command);
        }
        let params = command.get("params").and_then(Value::as_dictionary);
        let volume = command
            .get("volume")
            .or_else(|| params?.get("volume"))
            .and_then(number)?;
        ((0.0..=1.0).contains(&volume)).then_some(Self::Volume(volume as f32))
    }

    /// What a DACP request for `path` tells the stream: what it asks for,
    /// or the volume the speaker was set to, in dB (`dmcp.device-volume`)
    /// or of 100 (`dmcp.volume`).
    pub(crate) fn of_dacp(path: &str) -> Option<Self> {
        if let Some(command) = Command::of_dacp(path) {
            return Some(Self::Command(command));
        }
        let query = path.strip_prefix("/ctrl-int/1/setproperty?")?;
        query.split('&').find_map(|pair| {
            let (property, value) = pair.split_once('=')?;
            let value = value.parse().ok().filter(|value: &f32| value.is_finite())?;
            match property {
                "dmcp.device-volume" => Some(Self::Volume(volume_from_db(value))),
                "dmcp.volume" => Some(Self::Volume((value / 100.0).clamp(0.0, 1.0))),
                _ => None,
            }
        })
    }
}

/// How long a connection waits for its next request, all of it: one sent a
/// byte at a time takes no longer.
const IDLE: Duration = Duration::from_secs(30);
/// How many connections are open at once, and how many of them from one
/// address: a speaker asks on one or two.
const LIMITS: Limits = Limits {
    all: 32,
    from_one: 4,
};

/// The sender's remote control: where speakers ask, and the streams whose
/// speakers may. Takes no more requests once dropped.
pub struct Remote {
    id: u64,
    listening: Listening,
    streams: Streams,
}

/// Where each stream's speaker's asking goes, by its token.
type Streams = Arc<Mutex<HashMap<u32, Events<Event>>>>;

impl Remote {
    /// Take requests at a port of this computer's, at `address`: all its
    /// addresses, or, in a test, its loopback alone.
    pub fn start_at(address: Ipv4Addr) -> io::Result<Self> {
        Self::start_by(address, Clock::system())
    }

    /// As `start_at`, its requests timed by `clock`.
    fn start_by(address: Ipv4Addr, clock: Clock) -> io::Result<Self> {
        let streams = Streams::default();
        let asked = Arc::clone(&streams);
        let timed = (Connections::new(LIMITS), clock.clone());
        let listening = Listening::start(
            (address, 0).into(),
            "airplay remote",
            timed,
            |_| true,
            move |taken| serve(&taken, clock.clone(), &asked),
        )?;
        Ok(Self {
            id: rand::random(),
            listening,
            streams,
        })
    }

    /// What receivers know it by: its `DACP-ID`.
    pub fn id(&self) -> String {
        format!("{:016X}", self.id)
    }

    /// The port it takes requests at.
    pub fn port(&self) -> u16 {
        self.listening.address().port()
    }

    /// What to advertise, for receivers to find it by its id.
    pub fn service(&self) -> Service {
        let id = self.id();
        Service {
            kind: "_dacp._tcp.local.".into(),
            instance: format!("iTunes_Ctrl_{id}"),
            port: self.port(),
            txt: [
                ("txtvers", "1"),
                ("Ver", "131075"),
                ("DbId", id.as_str()),
                ("OSsi", "0x1F5"),
            ]
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect(),
        }
    }

    /// Take what a stream's speaker asks, sending it to `events`, till the
    /// token given back is dropped: the stream's `Active-Remote`.
    pub(crate) fn listen(&self, events: Events<Event>) -> Asking {
        let mut streams = lock(&self.streams);
        let token = loop {
            let token = rand::random::<u32>();
            if token != 0 && !streams.contains_key(&token) {
                break token;
            }
        };
        streams.insert(token, events);
        Asking {
            token,
            streams: Arc::clone(&self.streams),
        }
    }
}

impl fmt::Debug for Remote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Remote")
            .field("id", &self.id())
            .field("address", &self.listening.address())
            .finish_non_exhaustive()
    }
}

/// A stream's place at the remote control: its token, taken back once
/// dropped.
pub(crate) struct Asking {
    pub token: u32,
    streams: Streams,
}

impl Drop for Asking {
    fn drop(&mut self) {
        lock(&self.streams).remove(&self.token);
    }
}

/// A number in a property list, a real or an integer.
fn number(value: &Value) -> Option<f64> {
    value
        .as_real()
        .or_else(|| value.as_signed_integer().map(|number| number as f64))
}

/// Answer the requests on a connection `taken`, each to come whole within
/// `IDLE` of the last answer by the clock, the first of when it was taken:
/// each command, of a stream's speaker that's listened to, goes to that
/// stream, of `streams`. One turned away is asked no more on it.
fn serve(taken: &Taken, clock: Clock, streams: &Streams) {
    let mut stream = Deadline::timed_by(&*taken.stream, clock);
    stream.start_from(taken.at, IDLE);
    let mut reader = Reader::default();
    while let Ok(Some(request)) = reader.read(&mut stream, false) {
        let path = request.head.request().map(|(_, path)| path.to_owned());
        let token = request
            .header("Active-Remote")
            .and_then(|token| token.trim().parse::<u32>().ok());
        let events = token.and_then(|token| lock(streams).get(&token).cloned());
        let status = match (events, path) {
            (None, _) => "403 Forbidden",
            (Some(events), Some(path)) => {
                match Event::of_dacp(&path) {
                    Some(asked) => {
                        log::debug!("airplay: a speaker asks: {asked:?}");
                        events.send(asked);
                    }
                    None => log::debug!("airplay: a speaker asks for {path}, which is let be"),
                }
                "204 No Content"
            }
            (Some(_), None) => "400 Bad Request",
        };
        let reply = format!(
            "HTTP/1.1 {status}\r\nDAAP-Server: Plays\r\nContent-Type: application/x-dmap-tagged\r\n\
             Content-Length: 0\r\n\r\n"
        );
        stream.start(IDLE);
        if stream.write_all(reply.as_bytes()).is_err() || !status.starts_with('2') {
            break;
        }
    }
}

#[cfg(test)]
#[path = "tests/remote.rs"]
mod tests;
