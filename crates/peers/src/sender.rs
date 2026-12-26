//! The side that casts: pairing with a receiver with the PIN it shows
//! (`pair`), then sessions with it, each verified, which say what to play
//! and how, and hear how it goes (`Sender`). Requests wait for their
//! answers, matched by number. A thread of the session's reads what the
//! receiver says, and tells what happens over a channel.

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
    Changes, Command, Event, Load, MOST_NAME, MOST_SPEED, Opening, Pick, Request, Said, Status,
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

/// Start pairing, as the Plays called `name`, with the receiver at
/// `addresses`, which shows a PIN for it and the name: `Pairing::finish`
/// with the PIN shown. It refuses while another pairs with it.
pub fn pair(addresses: &[SocketAddr], name: &str) -> Result<Pairing> {
    let (mut stream, _) = connect_first(addresses, CONNECT)?;
    stream.set_read_timeout(Some(ANSWER))?;
    stream.set_write_timeout(Some(ANSWER))?;
    // M1 is the same whatever the PIN.
    let m1 = Tlv::decode(&Setup::new("").m1())?.with(Tag::Name, shown(name, MOST_NAME));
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

/// Ask the receiver at `addresses`, paired with as `paired`, to forget
/// this Plays, proven as it by pair-verify as `connect` is: it pairs with a
/// PIN again. One that forgot it already says so as it verifies
/// (`pairing::Error::Forgotten`).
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

/// Pairing with a receiver, which shows a PIN for it.
pub struct Pairing {
    stream: TcpStream,
    m2: Vec<u8>,
}

impl Pairing {
    /// Pair with `pin`, the PIN the receiver shows. A wrong one fails
    /// (`pairing::Error::WrongPin`), and the receiver shows that PIN no
    /// more: pair again for another.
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
    writer: Mutex<Sealed<TcpStream>>,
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

/// A session with a receiver paired with.
pub struct Sender {
    inner: Arc<Inner>,
    reader: Option<JoinHandle<()>>,
}

impl Sender {
    /// Connect to the receiver at `addresses` paired with as `paired`, as
    /// the Plays called `name` of `version`. What it tells comes over the
    /// channel, the last of it how the cast ended. A receiver that forgot
    /// this Plays fails with `pairing::Error::Forgotten`: pair again. One
    /// that isn't the receiver paired with fails with `Unproven`.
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
        let inner = Arc::new(Inner {
            writer: Mutex::new(Sealed::new(stream.try_clone()?, keys)),
            stream,
            state: Mutex::default(),
            events,
        });
        let reader = inner.start(reading)?;
        let sender = Self {
            inner,
            reader: Some(reader),
        };
        sender.ask(Opening::Hello {
            name: name.to_owned(),
            version: version.to_owned(),
        })?;
        Ok((sender, heard))
    }

    /// Play `load` in place of what it played.
    pub fn load(&self, load: &Load) -> Result<()> {
        self.tell(Command::Load(Box::new(load.clone())))
    }

    pub fn play(&self) -> Result<()> {
        self.tell(Command::Play)
    }

    pub fn pause(&self) -> Result<()> {
        self.tell(Command::Pause)
    }

    /// Go to `time` seconds in.
    pub fn seek(&self, time: f64) -> Result<()> {
        self.tell(Command::Seek { time })
    }

    /// Play `speed` times as fast: 1 at its own speed.
    pub fn set_speed(&self, speed: f64) -> Result<()> {
        self.tell(Command::Speed { speed })
    }

    /// Pause, and show the next frame, or the one before where not
    /// `forward`.
    pub fn step(&self, forward: bool) -> Result<()> {
        self.tell(Command::Step { forward })
    }

    /// 0 to 1.
    pub fn set_volume(&self, volume: f32, muted: bool) -> Result<()> {
        self.tell(Command::Volume { volume, muted })
    }

    pub fn set_tracks(&self, video: Pick, audio: Pick) -> Result<()> {
        self.tell(Command::Tracks { video, audio })
    }

    pub fn set_subtitles(&self, subtitles: Option<Subtitles>) -> Result<()> {
        self.tell(Command::Subtitles { subtitles })
    }

    pub fn set_changes(&self, changes: &Changes) -> Result<()> {
        self.tell(Command::Changes(changes.clone()))
    }

    /// What it's doing now, at the nearest speed Plays plays at, whatever
    /// it says.
    pub fn status(&self) -> Result<Status> {
        match self.ask(Command::Status)? {
            Said::Status { status, .. } => Ok(Status {
                speed: played_speed(status.speed),
                ..status
            }),
            said => Err(Error::protocol(format!("{said:?} for its status"))),
        }
    }

    /// Stop playing there, which ends the cast.
    pub fn stop(mut self) {
        // The receiver lets the connection go as it stops: no news here.
        lock(&self.inner.state).end();
        let _ = self.tell(Command::Stop);
        self.close();
    }

    fn tell(&self, command: Command) -> Result<()> {
        self.ask(command).map(drop)
    }

    /// Send `command`, and wait for its answer. Where that won't come, as
    /// the cast is over, how it ended was told by now.
    fn ask(&self, command: impl Serialize) -> Result<Said> {
        let inner = &self.inner;
        let (answer, answered) = mpsc::channel();
        let id = lock(&inner.state).waits(answer).ok_or(Error::Ended)?;
        let sent = write_line(&mut *lock(&inner.writer), &Request { id, command });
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

/// `speed`, as a sender takes it: no more than `MOST_SPEED` times faster
/// or slower, and its own where it isn't a number.
fn played_speed(speed: f64) -> f64 {
    match speed.is_nan() {
        true => 1.0,
        false => speed.clamp(1.0 / MOST_SPEED, MOST_SPEED),
    }
}

#[cfg(test)]
#[path = "tests/sender_fuzz.rs"]
mod fuzz;
#[cfg(test)]
#[path = "tests/sender.rs"]
mod tests;
