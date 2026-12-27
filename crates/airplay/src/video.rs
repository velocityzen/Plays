//! Plays a URL on a TV.
//!
//! A [`VideoSession`] opens a remote-control stream, puts the URL in the queue
//! of the TV, and controls it with commands. The TV reports its status on the
//! event connection. tvOS 18 and later support only this way.
//!
//! Some TVs refuse the stream. For them, the session uses the older requests
//! `/play`, `/rate`, `/scrub`, `/stop` and `/playback-info`.

use network::clock::Clock;
use network::events::Receiver;
use plist::{Dictionary, Value};

use crate::audio::volume_db;
use crate::connection::{Connection, Request};
use crate::credentials::Credentials;
use crate::device::Device;
use crate::error::{Error, Result};
use crate::property_list::brief_dictionary;
use crate::session::{Control, Event, Sender, command_body, unsigned};
use pairing::hex::uuid;

/// Within this of the end, a stopped item has played to it.
const END: f64 = 0.5;
/// The remote-control stream's type, and the kind of client it's for.
const REMOTE_CONTROL: u64 = 130;
const REMOTE_CONTROL_CLIENT: &str = "A6B27562-B43A-4F2D-B75F-82391E250194";

/// The playback status of a TV.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PlaybackInfo {
    /// The playback state.
    pub state: PlaybackState,
    /// The position, in seconds.
    pub position: f64,
    /// The duration in seconds, if the TV knows it.
    pub duration: Option<f64>,
    /// The position up to which the media is loaded without a gap, in seconds,
    /// if the TV reports it.
    pub loaded: Option<f64>,
}

/// The state of the playback on a TV.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlaybackState {
    /// The TV loads the media, or waits for more of it.
    Loading,
    /// The media is playing.
    Playing,
    /// The media is paused.
    Paused,
    /// The media played to its end, or was stopped.
    Ended,
}

/// Pairs with a TV that shows a PIN.
///
/// First call [`start`](Self::start), which makes the TV show the PIN. Then
/// ask the user for it, and call [`finish`](Self::finish).
pub struct PinPairing {
    connection: Connection,
}

impl PinPairing {
    /// Connects to `device`, and asks it to show a PIN.
    ///
    /// # Errors
    ///
    /// Returns an error if the TV cannot be reached, or refuses this computer.
    pub fn start(device: &Device) -> Result<Self> {
        let mut connection = Connection::open(&device.addresses)?;
        connection.start_pin()?;
        Ok(Self { connection })
    }

    /// Pairs with the `pin` from the user, and returns the credentials to
    /// store.
    ///
    /// # Errors
    ///
    /// Returns an error if the PIN is wrong, or if the TV is busy or gone.
    pub fn finish(mut self, pin: &str) -> Result<Credentials> {
        self.connection.pair_pin(pin)
    }
}

/// Gives a password to a receiver that needs one.
///
/// First call [`start`](Self::start), which connects to the receiver. Then ask
/// the user for the password, and call [`finish`](Self::finish).
pub struct PasswordPairing {
    connection: Connection,
    /// Whether it takes the password as the PIN of transient pairing.
    airplay2: bool,
}

impl PasswordPairing {
    /// Connects to `device`.
    ///
    /// # Errors
    ///
    /// Returns an error if the receiver cannot be reached.
    pub fn start(device: &Device) -> Result<Self> {
        let connection = Connection::open(&device.addresses)?;
        Ok(Self {
            connection,
            airplay2: device.airplay2(),
        })
    }

    /// Tests the `password` from the user, and returns the credentials to
    /// store.
    ///
    /// # Errors
    ///
    /// Returns an error if the password is wrong, or if the receiver is gone.
    pub fn finish(mut self, password: &str) -> Result<Credentials> {
        self.connection.try_password(password, self.airplay2)?;
        Ok(Credentials::password(password))
    }
}

/// How a TV is told what to play.
enum Way {
    /// Queued on the remote-control stream with this id.
    Queue { stream: String },
    /// With `/play`.
    Play,
}

/// A session that plays media on one TV.
pub struct VideoSession {
    control: Control,
    way: Way,
    /// Whether anything was seen playing, to tell an end from a start, as
    /// `/playback-info` says nothing both before and after.
    started: bool,
    /// The item's id, new for each queued; the one `/play` names.
    uuid: String,
    /// Whether an item was queued, which the next replaces.
    queued: bool,
    /// The sender's id, which `/play` says too.
    sender_id: String,
    /// The last command that asked, by number.
    asked: u64,
    /// Whether the queue was last set still: tvOS holds an item set still
    /// before it's ready as loading, ready and still, till it's set a rate
    /// again, and never says it's paused.
    still: bool,
    /// What it last said that was logged, and how that was read.
    heard: Option<(PlaybackState, Dictionary)>,
}

fn int(n: i64) -> Value {
    Value::Integer(n.into())
}

impl VideoSession {
    /// Connects to `device` with the `credentials` from an earlier pairing.
    ///
    /// `credentials` can be `None` if [`Device::pairing`] is `None` or
    /// `Transient`. The returned channel gets the events of the session.
    ///
    /// # Errors
    ///
    /// Returns an error if the TV cannot be reached, needs other credentials,
    /// or refuses the session.
    pub fn connect(
        device: &Device,
        credentials: Option<&Credentials>,
        sender: &Sender,
    ) -> Result<(Self, Receiver<Event>)> {
        Self::timed_by(device, credentials, sender, Clock::system())
    }

    /// Connects in the same way as [`connect`](Self::connect), but measures
    /// time with `clock`.
    ///
    /// The clock controls when the feedback is sent, and how long the TV can
    /// take to answer.
    ///
    /// # Errors
    ///
    /// Returns an error in the same cases as [`connect`](Self::connect).
    #[cfg(any(test, feature = "fake"))]
    pub fn connect_with_clock(
        device: &Device,
        credentials: Option<&Credentials>,
        sender: &Sender,
        clock: Clock,
    ) -> Result<(Self, Receiver<Event>)> {
        Self::timed_by(device, credentials, sender, clock)
    }

    fn timed_by(
        device: &Device,
        credentials: Option<&Credentials>,
        sender: &Sender,
        clock: Clock,
    ) -> Result<(Self, Receiver<Event>)> {
        if !device.shows_video() {
            return Err(Error::protocol("it doesn't show video"));
        }
        log::debug!(
            "airplay: {} is model {:?} by {:?}, features {:#x}, pairing {:?}",
            device.name,
            device.model,
            device.manufacturer.as_deref().unwrap_or_default(),
            device.features.0,
            device.pairing(),
        );
        let (mut control, events) = Control::connect(device, credentials, clock)?;
        control.setup(sender)?;
        let uri = control.uri();
        control.exchange(Request::rtsp("RECORD", uri))?;
        // Its answers to what's asked on the stream come on the event
        // connection: without one, it's told with `/play`.
        let way = if control.hears() {
            remote_control(&control, sender)?
        } else {
            log::debug!("airplay: no event connection; told with /play");
            Way::Play
        };
        if matches!(way, Way::Queue { .. }) {
            log::debug!("airplay: told by the play queue of a remote-control stream");
        }
        Ok((
            Self {
                control,
                way,
                started: false,
                uuid: uuid(),
                queued: false,
                sender_id: sender.id.clone(),
                asked: 0,
                still: false,
                heard: None,
            },
            events,
        ))
    }

    /// Returns the clock that the session uses.
    #[cfg(any(test, feature = "fake"))]
    pub fn clock(&self) -> &Clock {
        self.control.clock()
    }

    fn post(&self, path: String) -> Result<()> {
        self.control.exchange(Request::http("POST", path))?;
        Ok(())
    }

    fn set_property(&self, name: &str, value: Value) -> Result<()> {
        let mut body = Dictionary::new();
        body.insert("value".into(), value);
        self.control.exchange(
            Request::http("PUT", format!("/setProperty?{name}")).plist(Value::Dictionary(body)),
        )?;
        Ok(())
    }

    /// A command on the remote-control stream: `kind`, with `fields`.
    fn command<const N: usize>(&self, kind: &str, fields: [(&str, Value); N]) -> Result<()> {
        let Way::Queue { stream } = &self.way else {
            return Err(Error::protocol("no remote-control stream"));
        };
        let mut command = Dictionary::new();
        command.insert("type".into(), kind.into());
        for (key, value) in fields {
            command.insert(key.to_owned(), value);
        }
        self.control.exchange(
            Request::http("POST", "/command")
                .header("X-Apple-ProtocolVersion", 1)
                .header("X-Apple-Session-ID", &self.control.session_uuid)
                .header("X-Apple-StreamID", stream)
                .plist(command_body(command)),
        )?;
        Ok(())
    }

    /// Plays the media at `url`, from the position `start`.
    ///
    /// `start` and `duration` are in seconds. Give the `duration` if you know
    /// it, because some older TVs need it to find the start position. If
    /// `autoplay` is `false`, the media stays paused at the start position.
    ///
    /// # Errors
    ///
    /// Returns an error if the TV refuses, does not answer in time, or is
    /// gone.
    pub fn play(
        &mut self,
        url: &str,
        start: f64,
        duration: Option<f64>,
        autoplay: bool,
    ) -> Result<()> {
        log::debug!(
            "airplay: told to play from {} at {start:.1} s{}",
            origin(url).as_deref().unwrap_or("a URL with no host"),
            if autoplay { "" } else { ", paused" },
        );
        if matches!(self.way, Way::Play) {
            return self.play_url(url, start, duration, autoplay);
        }
        let before = std::mem::replace(&mut self.uuid, uuid());
        let mut item = Dictionary::new();
        item.insert("uuid".into(), self.uuid.clone().into());
        item.insert("mediaType".into(), "file".into());
        item.insert("Content-Location".into(), url.into());
        if start > 0.0 {
            item.insert("Start-Position".into(), time(start));
        }
        self.command("insertPlayQueueItem", [("item", Value::Dictionary(item))])?;
        // The one before plays on, or stays ended, till it goes.
        if std::mem::replace(&mut self.queued, true) {
            self.command("removePlayQueueItem", [("item", item_named(&before))])?;
        }
        // Paused at its end, rather than gone.
        self.command(
            "setProperty",
            [("property", "actionAtItemEnd".into()), ("value", int(1))],
        )?;
        self.set_rate(if autoplay { 1.0 } else { 0.0 })
    }

    fn play_url(
        &mut self,
        url: &str,
        start: f64,
        duration: Option<f64>,
        autoplay: bool,
    ) -> Result<()> {
        let mut body = Dictionary::new();
        let mut put = |key: &str, value: Value| {
            body.insert(key.to_owned(), value);
        };
        put("Content-Location", url.into());
        put("Start-Position-Seconds", start.into());
        // What an Apple TV 3 goes by: the share of the length, without
        // which it starts at the start.
        if let Some(duration) = duration.filter(|duration| *duration > 0.0) {
            put("Start-Position", (start / duration).clamp(0.0, 1.0).into());
        }
        put("uuid", self.uuid.clone().into());
        put("streamType", int(1));
        put("mediaType", "file".into());
        put("mightSupportStorePastisKeyRequests", true.into());
        put("playbackRestrictions", int(0));
        put("referenceRestrictions", int(3));
        put("volume", 1.0.into());
        put("rate", if autoplay { 1.0 } else { 0.0 }.into());
        put("SenderMACAddress", self.sender_id.clone().into());
        put("model", "iPhone14,3".into());
        put("osBuildVersion", "20G1116".into());
        put("clientBundleID", "com.apple.TVRemote".into());
        put("clientProcName", "AirPlay".into());
        put("secureConnectionMs", int(22));
        put("infoMs", int(122));
        put("connectMs", int(18));
        put("authMs", int(0));
        put("bonjourMs", int(0));
        put("postAuthMs", int(0));
        self.control.exchange(
            Request::http("POST", "/play")
                .header("X-Apple-ProtocolVersion", 1)
                .header("X-Apple-Stream-ID", 1)
                .header("X-Apple-Session-ID", self.uuid.to_lowercase())
                .plist(Value::Dictionary(body)),
        )?;
        self.started = false;
        self.set_property("isInterestedInDateRange", true.into())?;
        self.set_property("actionAtItemEnd", int(0))?;
        self.set_rate(if autoplay { 1.0 } else { 0.0 })?;
        // No end times: it plays to the end.
        for end in ["forwardEndTime", "reverseEndTime"] {
            let mut time = Dictionary::new();
            for key in ["flags", "value", "epoch", "timescale"] {
                time.insert(key.into(), int(0));
            }
            self.set_property(end, Value::Dictionary(time))?;
        }
        Ok(())
    }

    fn set_rate(&mut self, rate: f64) -> Result<()> {
        match self.way {
            Way::Queue { .. } => {
                self.still = rate <= 0.0;
                self.command("setRate", [("rate", rate.into())])
            }
            Way::Play => self.post(format!("/rate?value={rate:.6}")),
        }
    }

    /// Continues playback.
    ///
    /// # Errors
    ///
    /// Returns an error if the TV refuses, does not answer in time, or is
    /// gone.
    pub fn resume(&mut self) -> Result<()> {
        self.set_rate(1.0)
    }

    /// Pauses playback.
    ///
    /// # Errors
    ///
    /// Returns an error if the TV refuses, does not answer in time, or is
    /// gone.
    pub fn pause(&mut self) -> Result<()> {
        self.set_rate(0.0)
    }

    /// Moves to `position`, in seconds.
    ///
    /// # Errors
    ///
    /// Returns an error if the TV refuses, does not answer in time, or is
    /// gone.
    pub fn seek(&mut self, position: f64) -> Result<()> {
        match self.way {
            // Its item named, or it goes nowhere.
            Way::Queue { .. } => self.command(
                "seek",
                [("time", time(position)), ("item", item_named(&self.uuid))],
            ),
            Way::Play => self.post(format!("/scrub?position={position:.6}")),
        }
    }

    /// Changes the volume, from 0.0 to 1.0, or mutes the TV.
    ///
    /// # Errors
    ///
    /// Returns an error if the TV refuses, does not answer in time, or is
    /// gone.
    pub fn set_volume(&mut self, volume: f32, muted: bool) -> Result<()> {
        let uri = self.control.uri();
        self.control.exchange(
            Request::rtsp("SET_PARAMETER", uri)
                .parameters(format!("volume: {:.6}\r\n", volume_db(volume, muted))),
        )?;
        Ok(())
    }

    /// Asks the TV for its playback status.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Unplayable`] if the TV cannot play the media. Also
    /// returns an error if the TV refuses, does not answer in time, or is
    /// gone.
    pub fn playback_info(&mut self) -> Result<PlaybackInfo> {
        if matches!(self.way, Way::Queue { .. }) {
            let info = self.ask_queue()?;
            if let Some(why) = failure(&info) {
                log::debug!("airplay: it can't play it: {}", brief_dictionary(&info));
                return Err(Error::Unplayable(why));
            }
            // Set still before it was ready, it's set still again, once.
            if self.still && held_loading(&info, &self.uuid) {
                self.still = false;
                self.command("setRate", [("rate", 0.0.into())])?;
            }
            let read = read_queue_info(&info, &self.uuid);
            self.hear(read.state, info);
            return Ok(read);
        }
        let info = self
            .control
            .exchange(Request::http("GET", "/playback-info"))?
            .dictionary()
            .unwrap_or_default();
        if let Some(why) = failure(&info) {
            log::debug!("airplay: it can't play it: {}", brief_dictionary(&info));
            return Err(Error::Unplayable(why));
        }
        let read = read_playback_info(&info, self.started);
        if matches!(read.state, PlaybackState::Playing | PlaybackState::Paused) {
            self.started = true;
        }
        self.hear(read.state, info);
        Ok(read)
    }

    /// Log what it said, `info`, read as `state`, where that's news.
    fn hear(&mut self, state: PlaybackState, info: Dictionary) {
        if news(self.heard.as_ref(), state, &info) {
            log::debug!("airplay: it says {state:?}: {}", brief_dictionary(&info));
            self.heard = Some((state, info));
        }
    }

    /// What the queue says it's doing.
    fn ask_queue(&mut self) -> Result<Dictionary> {
        self.asked += 1;
        let id = self.asked;
        let unasked = self.control.forget_answers();
        if unasked > 0 {
            log::debug!("airplay: {unasked} answers to nothing asked, let go");
        }
        self.command(
            "playbackInfo",
            [
                ("kind", "request".into()),
                ("messageID", Value::Integer(id.into())),
            ],
        )?;
        let answer = self.control.answer(id)?;
        Ok(answer
            .get("info")
            .and_then(Value::as_dictionary)
            .cloned()
            .unwrap_or_default())
    }

    /// Stops playback and ends the session. A TV that is gone, or that ended
    /// the session itself, gets no requests.
    pub fn stop(self) {
        if !self.control.gone()
            && let Err(err) = self.post("/stop".into())
        {
            log::debug!("airplay: stop: {err}");
        }
        self.control.stop();
    }
}

/// Whether what a TV says, `info`, read as `state`, is news after what it
/// last said that was logged, `before`: another state, or anything else
/// while it loads, as that says why it doesn't play yet. Its position, as
/// it moves while it plays, isn't.
pub(crate) fn news(
    before: Option<&(PlaybackState, Dictionary)>,
    state: PlaybackState,
    info: &Dictionary,
) -> bool {
    before
        .is_none_or(|(was, said)| *was != state || state == PlaybackState::Loading && said != info)
}

/// Where `url` is, for logs: its scheme, host and port, without the user
/// it's for, or the path and query, which may hold secrets of their own.
pub(crate) fn origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    (!scheme.is_empty() && !host.is_empty()).then(|| format!("{scheme}://{host}"))
}

/// A remote-control stream to queue on, if the receiver takes one.
fn remote_control(control: &Control, sender: &Sender) -> Result<Way> {
    let mut stream = Dictionary::new();
    stream.insert("type".into(), Value::Integer(REMOTE_CONTROL.into()));
    stream.insert("controlType".into(), int(1));
    stream.insert("channelID".into(), format!("{}-RCS-1", sender.id).into());
    stream.insert("clientUUID".into(), uuid().into());
    stream.insert("clientTypeUUID".into(), REMOTE_CONTROL_CLIENT.into());
    let mut body = Dictionary::new();
    body.insert(
        "streams".into(),
        Value::Array(vec![Value::Dictionary(stream)]),
    );
    let request = Request::rtsp("SETUP", control.uri()).plist(Value::Dictionary(body));
    let answer = match control.exchange(request) {
        Ok(answer) => answer.dictionary().unwrap_or_default(),
        Err(Error::Status { status, .. }) => {
            log::debug!("airplay: no remote-control stream ({status}); told with /play");
            return Ok(Way::Play);
        }
        Err(err) => return Err(err),
    };
    let id = answer
        .get("streams")
        .and_then(Value::as_array)
        .and_then(|streams| streams.first())
        .and_then(Value::as_dictionary)
        .and_then(|stream| stream.get("streamID"));
    Ok(match unsigned(id) {
        Some(id) => Way::Queue {
            stream: id.to_string(),
        },
        None => Way::Play,
    })
}

/// A queued item, by its id.
fn item_named(uuid: &str) -> Value {
    let mut item = Dictionary::new();
    item.insert("uuid".into(), uuid.into());
    Value::Dictionary(item)
}

/// `seconds`, as a time in commands: to the millisecond.
pub(crate) fn time(seconds: f64) -> Value {
    let mut time = Dictionary::new();
    time.insert(
        "value".into(),
        Value::Integer(((seconds * 1000.0).round() as i64).into()),
    );
    time.insert("timescale".into(), int(1000));
    time.insert("flags".into(), int(1));
    time.insert("epoch".into(), int(0));
    Value::Dictionary(time)
}

/// The seconds a time in commands is, if it's a time: valid, and neither
/// infinite nor indefinite.
pub(crate) fn seconds(time: Option<&Value>) -> Option<f64> {
    let time = time?.as_dictionary()?;
    let field = |key: &str| time.get(key).and_then(Value::as_signed_integer);
    let flags = field("flags")?;
    let timescale = field("timescale").filter(|timescale| *timescale > 0)?;
    if flags & 1 == 0 || flags & 0x1C != 0 {
        return None;
    }
    Some(field("value")? as f64 / timescale as f64)
}

fn number(info: &Dictionary, key: &str) -> Option<f64> {
    let value = info.get(key)?;
    value
        .as_real()
        .or_else(|| value.as_signed_integer().map(|n| n as f64))
}

/// The seconds the time at `key` is, as the queue says times.
fn seconds_at(info: &Dictionary, key: &str) -> Option<f64> {
    seconds(info.get(key))
}

/// How far it says it's loaded on from `position`, without a gap, where
/// that's loaded: its ranges, each with a start and a duration, which
/// `time` reads. One with no length, or none that's a number, is no range.
fn loaded_from(
    position: f64,
    info: &Dictionary,
    time: fn(&Dictionary, &str) -> Option<f64>,
) -> Option<f64> {
    let ranges = info.get("loadedTimeRanges")?.as_array()?;
    let mut ranges: Vec<(f64, f64)> = ranges
        .iter()
        .filter_map(Value::as_dictionary)
        .filter_map(|range| {
            let start = time(range, "start")?;
            Some((start, start + time(range, "duration")?))
        })
        .filter(|(start, end)| start.is_finite() && end.is_finite() && start < end)
        .collect();
    ranges.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    ranges.into_iter().fold(None, |loaded, (start, end)| {
        let from = loaded.unwrap_or(position);
        if start <= from && from < end {
            Some(end)
        } else {
            loaded
        }
    })
}

fn flag(info: &Dictionary, key: &str) -> bool {
    info.get(key).and_then(Value::as_boolean).unwrap_or(false)
}

/// Why `/playback-info` says it couldn't play what it was told to, if it
/// does: its player's error.
fn failure(info: &Dictionary) -> Option<String> {
    let error = info.get("error")?;
    let field = |key: &str| error.as_dictionary().and_then(|error| error.get(key));
    let domain = field("domain")
        .and_then(Value::as_string)
        .unwrap_or("an unknown error");
    Some(match field("code").and_then(Value::as_signed_integer) {
        Some(code) => format!("{domain} {code}"),
        None => domain.to_owned(),
    })
}

/// Whether it's waiting for more of what plays: its buffer empty, and not
/// likely to keep up. An Apple TV 3 says its buffer is empty all the while
/// it plays on.
fn stalled(info: &Dictionary) -> bool {
    flag(info, "playbackBufferEmpty") && !flag(info, "playbackLikelyToKeepUp")
}

/// What `/playback-info` says; `started` is whether it was seen playing,
/// as it says nothing at all both before and after.
fn read_playback_info(info: &Dictionary, started: bool) -> PlaybackInfo {
    let position = number(info, "position").unwrap_or(0.0);
    let duration = number(info, "duration").filter(|duration| *duration > 0.0);
    let rate = number(info, "rate").unwrap_or(0.0);
    let state = match duration {
        None if started => PlaybackState::Ended,
        None => PlaybackState::Loading,
        Some(_) if !flag(info, "readyToPlay") => PlaybackState::Loading,
        Some(_) if rate > 0.0 && stalled(info) => PlaybackState::Loading,
        Some(_) if rate > 0.0 => PlaybackState::Playing,
        Some(duration) if position >= duration - END => PlaybackState::Ended,
        Some(_) => PlaybackState::Paused,
    };
    PlaybackInfo {
        state,
        position,
        duration,
        loaded: loaded_from(position, info, number),
    }
}

/// Whether the queue says `item` is ready and still, but loading: as tvOS
/// holds one set still before it was ready.
fn held_loading(info: &Dictionary, item: &str) -> bool {
    let of = info
        .get("item")
        .and_then(Value::as_dictionary)
        .and_then(|of| of.get("uuid"))
        .and_then(Value::as_string);
    of == Some(item)
        && flag(info, "readyToPlay")
        && info.get("playbackState").and_then(Value::as_string) == Some("loading")
        && number(info, "rate").unwrap_or(0.0) <= 0.0
}

/// What the queue says of `item`, the one it was last given: its own
/// state, while that's ready. Till it has it, it may speak of the one
/// before, which is loading this one.
fn read_queue_info(info: &Dictionary, item: &str) -> PlaybackInfo {
    let of = info
        .get("item")
        .and_then(Value::as_dictionary)
        .and_then(|of| of.get("uuid"))
        .and_then(Value::as_string);
    if of.is_some_and(|of| of != item) {
        return PlaybackInfo {
            state: PlaybackState::Loading,
            position: 0.0,
            duration: None,
            loaded: None,
        };
    }
    let position = seconds_at(info, "position").unwrap_or(0.0);
    let duration = seconds_at(info, "duration").filter(|duration| *duration > 0.0);
    let state = match info.get("playbackState").and_then(Value::as_string) {
        Some("stopped") => PlaybackState::Ended,
        // Paused, as it says when what it was given doesn't come.
        _ if !flag(info, "readyToPlay") => PlaybackState::Loading,
        Some("playing") if flag(info, "playbackBufferEmpty") => PlaybackState::Loading,
        Some("playing") => PlaybackState::Playing,
        Some("paused") if duration.is_some_and(|duration| position >= duration - END) => {
            PlaybackState::Ended
        }
        Some("paused") => PlaybackState::Paused,
        _ => PlaybackState::Loading,
    };
    PlaybackInfo {
        state,
        position,
        duration,
        loaded: loaded_from(position, info, seconds_at),
    }
}

#[cfg(test)]
#[path = "tests/video_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/video.rs"]
mod tests;
