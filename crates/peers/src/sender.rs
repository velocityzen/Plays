//! The sender, which is the side that controls the playback.
//!
//! Use [`pair`] once with each receiver. Then use [`Sender::connect`] for each
//! cast. A request waits for its answer. Another thread reads from the
//! connection and reports events through a channel.

use std::collections::HashMap;
use std::io;
use std::mem;
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use network::events::{Events, Receiver};
use network::{connect_first, lock};
use pairing::channel::Sealed;
use pairing::tlv8::{Tag, Tlv};
use pairing::{Paired, Setup, Verify};
use serde::Serialize;
use threads::Ended;

use crate::error::{Error, Result};
use crate::message::{
    Changes, Command, Event, Load, MAX_NAME, MAX_SPEED, Opening, Pick, Request, Said, Status,
    Subtitles, shown,
};
use crate::wire::{self, Kind, Lines, expect, write_frame, write_line};

/// How long a receiver has to take a connection, at each address.
const CONNECT: Duration = Duration::from_secs(5);
/// How long it has to answer.
const ANSWER: Duration = Duration::from_secs(10);

/// What a pairing message's error code says of a receiver refusing.
const MAX_TRIES: u8 = 5;
const BUSY: u8 = 7;
const BACKOFF: u8 = 3;

/// Starts to pair with the receiver at `addresses`.
///
/// The receiver shows a PIN together with `name`, the name of this sender.
/// Pass the PIN to [`Pairing::finish`].
///
/// # Errors
///
/// Returns an error if the receiver cannot be reached or refuses. It refuses
/// while another sender is pairing.
pub fn pair(addresses: &[SocketAddr], name: &str) -> Result<Pairing> {
    let (mut stream, _) = connect_first(addresses, CONNECT)?;
    stream.set_read_timeout(Some(ANSWER))?;
    stream.set_write_timeout(Some(ANSWER))?;
    // M1 is the same whatever the PIN.
    let m1 = Tlv::decode(&Setup::new("").m1())?.with(Tag::Name, shown(name, MAX_NAME));
    write_frame(&mut stream, Kind::Setup, &m1.encode())?;
    let m2 = expect(&mut stream, Kind::Setup)?;
    let refused = Tlv::decode(&m2)?
        .get(Tag::Error)
        .and_then(|code| code.first().copied());
    match refused {
        None => Ok(Pairing { stream, m2 }),
        Some(BUSY) => Err(Error::Refused("it's pairing with another Plays".into())),
        Some(BACKOFF) => Err(Error::Refused(
            "it shows no PIN for a while after a pairing there was cancelled: try again later"
                .into(),
        )),
        Some(MAX_TRIES) => Err(Error::Refused(
            "it takes no PIN after so many wrong ones: turn its receiving off and on".into(),
        )),
        Some(_) => Err(Error::Refused("it isn't taking pairings".into())),
    }
}

/// Asks the receiver at `addresses` to remove the pairing `paired`.
///
/// # Errors
///
/// Returns an error if the receiver cannot be reached. Returns
/// [`pairing::Error::Forgotten`] if the receiver already removed the pairing.
pub fn forget(addresses: &[SocketAddr], paired: &Paired) -> Result<()> {
    let (mut stream, _) = connect_first(addresses, CONNECT)?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(ANSWER))?;
    stream.set_write_timeout(Some(ANSWER))?;
    let secret = verify(&mut stream, paired)?;
    let keys = wire::keys(&secret);
    let mut writer = Sealed::new(stream.try_clone()?, keys);
    write_line(
        &mut writer,
        &Request {
            id: 1,
            command: Opening::Forget,
        },
    )?;
    let mut lines = Lines::new(Sealed::new(stream, keys));
    while let Some(line) = lines.next()? {
        match heard(&line).map_err(Error::protocol)? {
            Some(Said::Done { re: 1 }) => return Ok(()),
            Some(Said::Refused { re: 1, why }) => return Err(Error::Refused(why)),
            _ => {}
        }
    }
    Err(Error::Ended)
}

/// A pairing that waits for the PIN.
pub struct Pairing {
    stream: TcpStream,
    m2: Vec<u8>,
}

impl Pairing {
    /// Completes the pairing with the `pin` that the receiver shows.
    ///
    /// Store the result, because each [`Sender::connect`] needs it.
    ///
    /// # Errors
    ///
    /// Returns [`pairing::Error::WrongPin`] if the PIN is wrong. That PIN is
    /// not valid anymore, so call [`pair`] again for a new one.
    pub fn finish(mut self, pin: &str) -> Result<Paired> {
        let mut setup = Setup::new(pin);
        let m3 = setup.m3(&self.m2)?;
        let m4 = self.exchange(&m3)?;
        setup.m4(&m4)?;
        let m6 = self.exchange(&setup.m5()?)?;
        Ok(setup.m6(&m6)?)
    }

    fn exchange(&mut self, message: &[u8]) -> Result<Vec<u8>> {
        write_frame(&mut self.stream, Kind::Setup, message)?;
        Ok(expect(&mut self.stream, Kind::Setup)?)
    }
}

struct Inner {
    /// To shut down, which ends the reading thread.
    stream: TcpStream,
    state: Mutex<State>,
    events: Events<Event>,
}

/// What those who ask and the thread that reads the answers go by.
#[derive(Default)]
struct State {
    /// The number of the last request.
    last: u64,
    /// Requests waiting for their answers: none once nothing reads them.
    waiting: HashMap<u64, mpsc::Sender<Said>>,
    stage: Stage,
}

/// How far a cast is.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Stage {
    /// A thread reads what the receiver says: requests wait for their
    /// answers.
    #[default]
    On,
    /// As `On`, but we are ending it, so it ending isn't news.
    Ending,
    /// Nothing reads it any more: said by the thread's end alone.
    Over,
}

/// A connection to a paired receiver, which controls one cast.
pub struct Sender {
    inner: Arc<Inner>,
    writer: Sealed<TcpStream>,
    reader: Option<JoinHandle<()>>,
}

impl Sender {
    /// Connects to the receiver at `addresses`.
    ///
    /// Pass the result of the pairing as `paired`, and the `name` and the
    /// `version` of this sender. The returned channel reports events. Its last
    /// event says why the cast ended.
    ///
    /// # Errors
    ///
    /// - [`pairing::Error::Forgotten`]: the receiver removed the pairing. Pair
    ///   again.
    /// - [`pairing::Error::Unproven`]: another device answered, not the paired
    ///   receiver.
    /// - Another error: the receiver cannot be reached or did not answer in
    ///   time.
    pub fn connect(
        addresses: &[SocketAddr],
        paired: &Paired,
        name: &str,
        version: &str,
    ) -> Result<(Self, Receiver<Event>)> {
        let (mut stream, _) = connect_first(addresses, CONNECT)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(ANSWER))?;
        stream.set_write_timeout(Some(ANSWER))?;
        let secret = verify(&mut stream, paired)?;
        stream.set_read_timeout(None)?;
        let keys = wire::keys(&secret);
        let reading = Sealed::new(stream.try_clone()?, keys);
        let (events, heard) = network::events::events();
        let writer = Sealed::new(stream.try_clone()?, keys);
        let inner = Arc::new(Inner {
            stream,
            state: Mutex::default(),
            events,
        });
        let reader = inner.start(reading)?;
        let mut sender = Self {
            inner,
            writer,
            reader: Some(reader),
        };
        sender.ask(Opening::Hello {
            name: name.to_owned(),
            version: version.to_owned(),
        })?;
        Ok((sender, heard))
    }

    /// Loads media, and replaces the current media.
    ///
    /// # Errors
    ///
    /// Returns an error if the receiver refuses, does not answer in time, or
    /// is gone.
    pub fn load(&mut self, load: &Load) -> Result<()> {
        self.tell(Command::Load(Box::new(load.clone())))
    }

    /// Starts or resumes playback.
    ///
    /// # Errors
    ///
    /// Returns an error if the receiver refuses, does not answer in time, or
    /// is gone.
    pub fn play(&mut self) -> Result<()> {
        self.tell(Command::Play)
    }

    /// Pauses playback.
    ///
    /// # Errors
    ///
    /// Returns an error if the receiver refuses, does not answer in time, or
    /// is gone.
    pub fn pause(&mut self) -> Result<()> {
        self.tell(Command::Pause)
    }

    /// Moves to the position `time`, in seconds.
    ///
    /// # Errors
    ///
    /// Returns an error if the receiver refuses, does not answer in time, or
    /// is gone.
    pub fn seek(&mut self, time: f64) -> Result<()> {
        self.tell(Command::Seek { time })
    }

    /// Changes the playback speed. The normal speed is 1.0.
    ///
    /// # Errors
    ///
    /// Returns an error if the receiver refuses, does not answer in time, or
    /// is gone.
    pub fn set_speed(&mut self, speed: f64) -> Result<()> {
        self.tell(Command::Speed { speed })
    }

    /// Pauses and shows the next frame, or the previous frame if `forward` is
    /// `false`.
    ///
    /// # Errors
    ///
    /// Returns an error if the receiver refuses, does not answer in time, or
    /// is gone.
    pub fn step(&mut self, forward: bool) -> Result<()> {
        self.tell(Command::Step { forward })
    }

    /// Changes the volume, from 0.0 to [`effects::MAX_VOLUME`], and mutes or
    /// unmutes the sound.
    ///
    /// # Errors
    ///
    /// Returns an error if the receiver refuses, does not answer in time, or
    /// is gone.
    pub fn set_volume(&mut self, volume: f32, muted: bool) -> Result<()> {
        self.tell(Command::Volume { volume, muted })
    }

    /// Changes the video stream and the audio stream.
    ///
    /// # Errors
    ///
    /// Returns an error if the receiver refuses, does not answer in time, or
    /// is gone.
    pub fn set_tracks(&mut self, video: Pick, audio: Pick) -> Result<()> {
        self.tell(Command::Tracks { video, audio })
    }

    /// Changes the subtitles. `None` hides them.
    ///
    /// # Errors
    ///
    /// Returns an error if the receiver refuses, does not answer in time, or
    /// is gone.
    pub fn set_subtitles(&mut self, subtitles: Option<Subtitles>) -> Result<()> {
        self.tell(Command::Subtitles { subtitles })
    }

    /// Changes how the picture, the sound and the subtitles are shown.
    ///
    /// # Errors
    ///
    /// Returns an error if the receiver refuses, does not answer in time, or
    /// is gone.
    pub fn set_changes(&mut self, changes: &Changes) -> Result<()> {
        self.tell(Command::Changes(changes.clone()))
    }

    /// Asks for the current status.
    ///
    /// The speed in the result is rounded to the nearest speed that Plays
    /// supports.
    ///
    /// # Errors
    ///
    /// Returns an error if the receiver refuses, does not answer in time, or
    /// is gone.
    pub fn status(&mut self) -> Result<Status> {
        match self.ask(Command::Status)? {
            Said::Status { status, .. } => Ok(Status {
                speed: played_speed(status.speed),
                ..status
            }),
            said => Err(Error::protocol(format!("{said:?} for its status"))),
        }
    }

    /// Stops playback and ends the cast.
    pub fn stop(mut self) {
        // The receiver lets the connection go as it stops: no news here.
        lock(&self.inner.state).end();
        let _ = self.tell(Command::Stop);
        self.close();
    }

    fn tell(&mut self, command: Command) -> Result<()> {
        self.ask(command).map(drop)
    }

    /// Send `command`, and wait for its answer. Where that won't come, as
    /// the cast is over, how it ended was told by now.
    fn ask(&mut self, command: impl Serialize) -> Result<Said> {
        let inner = &self.inner;
        let (answer, answered) = mpsc::channel();
        let id = lock(&inner.state).waits(answer).ok_or(Error::Ended)?;
        let sent = write_line(&mut self.writer, &Request { id, command });
        let sent = match sent {
            // Closed there: how it ended is among what's yet to be read.
            Err(err) if is_closed(&err) => Ok(()),
            sent => sent,
        };
        let said = sent.map(|()| answered.recv_timeout(ANSWER));
        lock(&inner.state).waiting.remove(&id);
        match said? {
            Ok(Said::Refused { why, .. }) => Err(Error::Refused(why)),
            Ok(said) => Ok(said),
            Err(RecvTimeoutError::Timeout) => Err(Error::Timeout),
            Err(RecvTimeoutError::Disconnected) => Err(Error::Ended),
        }
    }

    fn close(&mut self) {
        lock(&self.inner.state).end();
        let _ = self.inner.stream.shutdown(Shutdown::Both);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        self.close();
    }
}

/// Pair-verify on `stream`: the session's secret.
fn verify(stream: &mut TcpStream, paired: &Paired) -> Result<[u8; 32]> {
    let mut verify = Verify::new(paired);
    write_frame(stream, Kind::Verify, &verify.m1())?;
    let m2 = expect(stream, Kind::Verify)?;
    let m3 = verify.m3(&m2)?;
    write_frame(stream, Kind::Verify, &m3)?;
    let m4 = expect(stream, Kind::Verify)?;
    Ok(verify.m4(&m4)?)
}

impl State {
    /// We are ending the cast, unless it's over.
    fn end(&mut self) {
        if self.stage == Stage::On {
            self.stage = Stage::Ending;
        }
    }

    /// Have the next request wait for its `answer`: its number, or none
    /// where nothing reads answers any more.
    fn waits(&mut self, answer: mpsc::Sender<Said>) -> Option<u64> {
        (self.stage != Stage::Over).then(|| {
            self.last += 1;
            self.waiting.insert(self.last, answer);
            self.last
        })
    }
}

impl Inner {
    /// Start the thread that reads what the receiver says over `reading`.
    fn start(self: &Arc<Self>, reading: Sealed<TcpStream>) -> io::Result<JoinHandle<()>> {
        let (inner, over) = (Arc::clone(self), Arc::clone(self));
        threads::start(
            "plays sender".into(),
            move || read(&inner, reading),
            move |ended| over.ended(ended),
        )
    }

    /// Nothing reads what the receiver says any more. How the cast ended is
    /// told, unless we ended it, in the same step as those waiting are let
    /// go of and no other may wait: whoever is told that it's over finds
    /// out how.
    fn ended(&self, ended: Ended<Event>) {
        let mut state = lock(&self.state);
        let news = mem::replace(&mut state.stage, Stage::Over) == Stage::On;
        let over = ended.how().unwrap_or_else(|said| {
            log::error!("reading what a Plays cast to says stopped: {said}");
            Event::Gone
        });
        if news {
            self.events.last(over);
        }
        state.waiting.clear();
        drop(state);
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

/// Read what the receiver says till the connection ends: answers to those
/// waiting, and what happens over the channel. How it ended.
fn read(inner: &Inner, reading: Sealed<TcpStream>) -> Event {
    let mut lines = Lines::new(reading);
    loop {
        let line = match lines.next() {
            Ok(Some(line)) => line,
            Ok(None) => return Event::Gone,
            Err(err) => {
                log::info!("a cast to a Plays ended: {err}");
                return Event::Gone;
            }
        };
        let said = match heard(&line) {
            Ok(Some(said)) => said,
            Ok(None) => continue,
            Err(why) => {
                log::warn!("a Plays cast to said what isn't Plays: {why}");
                return Event::Gone;
            }
        };
        if let Some(re) = said.answers() {
            if let Some(waiting) = lock(&inner.state).waiting.remove(&re) {
                let _ = waiting.send(said);
            }
            continue;
        }
        match said {
            Said::Ended => {
                inner.events.send(Event::Ended);
            }
            Said::Stopped => return Event::Stopped,
            Said::Replaced => return Event::Replaced,
            Said::Failed { why } => return Event::Failed(why),
            Said::Forgot => return Event::Forgotten,
            Said::Done { .. } | Said::Status { .. } | Said::Refused { .. } => {}
        }
    }
}

/// Whether writing failed with `err` as the other side closed the
/// connection.
fn is_closed(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::BrokenPipe
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::NotConnected
    )
}

/// What a line from a receiver says: `None` for what a newer one says
/// that isn't known here, and why not where it isn't JSON.
pub(crate) fn heard(line: &[u8]) -> std::result::Result<Option<Said>, String> {
    let value: serde_json::Value = serde_json::from_slice(line).map_err(|err| err.to_string())?;
    Ok(serde_json::from_value(value).ok())
}

/// `speed`, as a sender takes it: no more than `MAX_SPEED` times faster
/// or slower, and its own where it isn't a number.
fn played_speed(speed: f64) -> f64 {
    match speed.is_nan() {
        true => 1.0,
        false => speed.clamp(1.0 / MAX_SPEED, MAX_SPEED),
    }
}

#[cfg(test)]
#[path = "tests/sender_fuzz.rs"]
mod fuzz;
#[cfg(test)]
#[path = "tests/sender.rs"]
mod tests;
