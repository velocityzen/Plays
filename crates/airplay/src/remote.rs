//! Commands from a speaker to the sender.
//!
//! A user can control playback with the buttons of a speaker, with its touch
//! surface, with a voice assistant, or with the remote of a TV. The speaker
//! then sends a [`Command`]. There are two ways:
//!
//! - An AirPlay 2 receiver uses the event connection of the session. The
//!   command has a four-letter code, a number, or both.
//! - Other receivers use DACP, the remote-control protocol of iTunes. They
//!   find the [`Remote`] of the sender with mDNS, and send HTTP requests to
//!   it. A token in each request tells which stream it is for. The application
//!   holds the table of the tokens ([`Streams`]).

use std::collections::HashMap;
use std::fmt;
use std::io::{self, Write};
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use network::clock::Clock;
use network::events::Events;
use network::http::{Deadline, Reader};
use network::listening::{Connections, Limits, Listening, Taken};
use network::mdns::Service;
use plist::{Dictionary, Value};

use crate::audio::volume_from_db;
use crate::session::Event;

/// A command from a speaker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Pause if the media plays. Play if it is paused.
    PlayPause,
    /// Play.
    Play,
    /// Pause.
    Pause,
    /// Stop.
    Stop,
    /// Go to the next item.
    Next,
    /// Go to the previous item.
    Previous,
    /// Play forward fast, until [`Resume`](Self::Resume).
    FastForward,
    /// Play backward fast, until [`Resume`](Self::Resume).
    Rewind,
    /// Return to the normal speed.
    Resume,
    /// Increase the volume.
    VolumeUp,
    /// Decrease the volume.
    VolumeDown,
    /// Mute or unmute the sound.
    MuteToggle,
    /// Go to this position.
    Seek(Duration),
    /// Go forward by this duration.
    SkipForward(Duration),
    /// Go back by this duration.
    SkipBack(Duration),
}

/// The longest a seek or a skip is taken to be: past it, a number is no
/// real one (about 115 days).
const MAX_SECONDS: f64 = 1e7;

impl Command {
    /// Reads a command in the format of the MediaRemote framework.
    ///
    /// The four-letter code in `value` comes first. If it is missing, this
    /// function uses the number in `modernMediaRemoteCommand`. Returns `None`
    /// if the command is not known.
    pub fn of_media_remote(command: &Dictionary) -> Option<Self> {
        let params = command.get("params").and_then(Value::as_dictionary);
        let seconds = |key: &str| {
            let seconds = params?.get(key).and_then(number)?;
            let seconds = Some(seconds).filter(|seconds| (0.0..MAX_SECONDS).contains(seconds))?;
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

    /// Reads a command from the path of a DACP request, such as
    /// `/ctrl-int/1/playpause`.
    ///
    /// Returns `None` if the command is not known.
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

/// The streams whose speakers can send commands to a [`Remote`], each with its
/// token.
///
/// Hold it behind a lock of your own, and implement [`StreamsKeeper`] so that
/// the remote control can reach it. A stream is in the table from its
/// connection until it ends.
#[derive(Default)]
pub struct Streams(HashMap<u32, Events<Event>>);

impl Streams {
    /// Creates a table without streams.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the tokens of the streams, in no order.
    pub fn tokens(&self) -> impl Iterator<Item = u32> {
        self.0.keys().copied()
    }

    /// Have what a stream's speaker asks go to `events`: the stream's token,
    /// which no other has, and which isn't 0.
    fn add(&mut self, events: Events<Event>) -> u32 {
        let token = loop {
            let token = rand::random::<u32>();
            if token != 0 && !self.0.contains_key(&token) {
                break token;
            }
        };
        self.0.insert(token, events);
        token
    }
}

/// Holds the [`Streams`] of a [`Remote`] behind a lock.
///
/// The threads of the remote control and of the streams reach the table only
/// through this trait.
pub trait StreamsKeeper: Send + Sync + 'static {
    /// Locks the table, calls `act` with it, and returns the result of `act`.
    fn with<T>(&self, act: impl FnOnce(&mut Streams) -> T) -> T;
}

/// What's asked of a `StreamsKeeper`, whichever it is.
trait Reach: Send + Sync {
    fn add(&self, events: Events<Event>) -> u32;
    fn remove(&self, token: u32);
    /// Where what the speaker of `token` asks goes, if a stream has that.
    fn find(&self, token: u32) -> Option<Events<Event>>;
}

impl<K: StreamsKeeper> Reach for K {
    fn add(&self, events: Events<Event>) -> u32 {
        self.with(|streams| streams.add(events))
    }

    fn remove(&self, token: u32) {
        // Let go of once the table is, as it may wake who hears it.
        drop(self.with(|streams| streams.0.remove(&token)));
    }

    fn find(&self, token: u32) -> Option<Events<Event>> {
        self.with(|streams| streams.0.get(&token).cloned())
    }
}

/// The remote control of the sender, which accepts commands from speakers with
/// DACP.
///
/// Several streams can share one remote control. It stops when this value is
/// dropped.
pub struct Remote {
    id: u64,
    listening: Listening,
    streams: Arc<dyn Reach>,
}

impl Remote {
    /// Starts to accept commands at `address`, on a port that the system
    /// chooses. Use `0.0.0.0` for all addresses of this computer.
    ///
    /// The remote control reaches the table of the streams with `keeper`. It
    /// refuses a request with a token that is not in the table.
    ///
    /// # Errors
    ///
    /// Returns an error if no port can be opened, or if a thread cannot start.
    pub fn start_at<K: StreamsKeeper>(address: Ipv4Addr, keeper: Arc<K>) -> io::Result<Self> {
        Self::start_with_clock(address, keeper, Clock::system())
    }

    /// As `start_at`, its requests timed by `clock`.
    fn start_with_clock(
        address: Ipv4Addr,
        streams: Arc<dyn Reach>,
        clock: Clock,
    ) -> io::Result<Self> {
        let asked = Arc::clone(&streams);
        let timed = (Connections::new(LIMITS), clock.clone());
        let listening = Listening::start(
            (address, 0).into(),
            "airplay remote",
            timed,
            |_| true,
            move |taken| serve(&taken, clock.clone(), &*asked),
        )?;
        Ok(Self {
            id: rand::random(),
            listening,
            streams,
        })
    }

    /// Returns the id by which speakers find the remote control (`DACP-ID`).
    pub fn id(&self) -> String {
        format!("{:016X}", self.id)
    }

    /// Returns the port that accepts commands.
    pub fn port(&self) -> u16 {
        self.listening.address().port()
    }

    /// Returns the mDNS service to announce, so that speakers find the remote
    /// control.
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
        Asking {
            token: self.streams.add(events),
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
    streams: Arc<dyn Reach>,
}

impl Drop for Asking {
    fn drop(&mut self) {
        self.streams.remove(self.token);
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
fn serve(taken: &Taken, clock: Clock, streams: &dyn Reach) {
    let mut stream = Deadline::with_clock(&*taken.stream, clock);
    stream.start_from(taken.at, IDLE);
    let mut reader = Reader::default();
    while let Ok(Some(request)) = reader.read(&mut stream, false) {
        let path = request.head.request().map(|(_, path)| path.to_owned());
        let token = request
            .header("Active-Remote")
            .and_then(|token| token.trim().parse::<u32>().ok());
        let events = token.and_then(|token| streams.find(token));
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
