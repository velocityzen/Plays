//! An extension connected to a server: registered with it, which the user
//! allows once in Roon, and told its zones as they change. It's connected
//! while it can be, and tries again when it's lost. A thread keeps the
//! connection, by the client's clock, which a test steps, and another
//! reads it; requests wait for their answers, matched by id.

use std::collections::HashMap;
use std::io;
use std::mem;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use network::clock::{self, Clock};
use network::events::Receiver;
use network::lock;
use network::sync::Stop;
use serde_json::{Value, json};

use crate::channel::{Channel, Reading};
use crate::error::{Error, Result};
use crate::moo::{Message, Verb};
use crate::session::{Event, Heard, Session, Track};
use crate::sood::Server;
use crate::zones::{Zone, Zones};

/// How long the server may say nothing before it's taken to be gone: it
/// pings every few seconds.
pub(crate) const SILENCE: Duration = Duration::from_secs(20);
/// How long after losing the server it's connected to again.
pub(crate) const AGAIN: Duration = Duration::from_secs(10);
/// How long the server has to answer a request.
pub(crate) const ANSWER: Duration = Duration::from_secs(10);

const PING: &str = "com.roonlabs.ping:1/ping";
const REGISTER: &str = "com.roonlabs.registry:1/register";
const SUBSCRIBE: &str = "com.roonlabs.transport:2/subscribe_zones";

/// What an extension says it is, as Roon's settings list it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Extension {
    /// Its id, as `com.example.extension`, which the server knows it by.
    pub id: String,
    pub name: String,
    pub version: String,
    pub publisher: String,
}

/// How far a client is with its server.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Standing {
    /// Not connected: yet, or until it's tried again.
    Away,
    /// Connected, and waiting for the user to enable the extension in
    /// Roon.
    Asking,
    /// Enabled: it's told the zones, and may play.
    Enabled,
}

/// An answer to a request.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Answer {
    pub(crate) name: String,
    pub(crate) body: Value,
    /// Whether no more come.
    pub(crate) last: bool,
}

/// Who a request's answers go to.
#[derive(Clone)]
pub(crate) enum Asker {
    /// Whoever waits for the one there is.
    Waits(clock::Sender<Answer>),
    Register,
    Zones,
    /// The session it began, till that's over.
    Session(Arc<Heard>),
    /// The session that plays the track, till that's over.
    Track(Arc<Heard>, Track),
    /// No one.
    None,
}

struct State {
    standing: Standing,
    /// None while away.
    channel: Option<Arc<Channel>>,
    /// What the server gave to be known by again.
    token: Option<String>,
    zones: Zones,
    /// What was asked, by its id, until its last answer.
    asked: HashMap<u64, Asker>,
    /// The next request's id.
    next: u64,
    /// When the server last said anything.
    heard: Instant,
    /// Told once the server is asked to let it in.
    asking: Vec<clock::Sender<()>>,
    /// Told once it's enabled; let go of when it's away.
    awaited: Vec<clock::Sender<()>>,
}

pub(crate) struct Inner {
    server: Server,
    extension: Extension,
    pub(crate) clock: Clock,
    state: Mutex<State>,
    /// Given each new token.
    keep: Box<dyn Fn(&str) + Send + Sync>,
    stop: Stop,
}

/// A client's threads, ended with the last of its clones.
struct Running {
    inner: Arc<Inner>,
    thread: Option<JoinHandle<()>>,
}

/// An extension connected to a server, while it can be. Its clones are the
/// same one, connected until the last is let go of.
#[derive(Clone)]
pub struct Client(Arc<Running>);

impl Client {
    /// Connect to `server` as `extension`, known by the `token` it gave
    /// the last time, if it did; `keep` is given each it gives. It goes on
    /// in the background.
    pub fn start(
        server: Server,
        extension: Extension,
        token: Option<String>,
        keep: impl Fn(&str) + Send + Sync + 'static,
    ) -> Result<Self> {
        Self::start_by(server, extension, token, keep, Clock::system())
    }

    /// As `start`, timed by `clock`: how long the server may say nothing,
    /// when it's connected to again, and how long it's waited to be
    /// enabled. A test steps it.
    pub fn start_by(
        server: Server,
        extension: Extension,
        token: Option<String>,
        keep: impl Fn(&str) + Send + Sync + 'static,
        clock: Clock,
    ) -> Result<Self> {
        let inner = Arc::new(Inner {
            server,
            extension,
            state: Mutex::new(State {
                standing: Standing::Away,
                channel: None,
                token,
                zones: Zones::default(),
                asked: HashMap::new(),
                next: 0,
                heard: clock.now(),
                asking: Vec::new(),
                awaited: Vec::new(),
            }),
            clock,
            keep: Box::new(keep),
            stop: Stop::default(),
        });
        let running = Arc::clone(&inner);
        let thread = thread::Builder::new()
            .name("roon client".into())
            .spawn(move || run(&running))?;
        Ok(Self(Arc::new(Running {
            inner,
            thread: Some(thread),
        })))
    }

    /// The server it's a client of, where it was when started.
    pub fn server(&self) -> &Server {
        &self.0.inner.server
    }

    pub fn standing(&self) -> Standing {
        self.0.inner.state().standing
    }

    /// Wait `within` at most for the server to be asked to let the
    /// extension in, from when the user finds it in Roon's Settings.
    pub fn asked(&self, within: Duration) -> Result<()> {
        let inner = &self.0.inner;
        let (told, asked) = clock::channel(&inner.clock);
        {
            let mut state = inner.state();
            if state.standing != Standing::Away {
                return Ok(());
            }
            state.asking.push(told);
        }
        (asked.recv_within(within)).map_err(|_| Error::Unreachable)
    }

    /// Wait `within` at most for the extension to be enabled: at once where
    /// it is, or the server can't be reached.
    pub fn enabled(&self, within: Duration) -> Result<()> {
        let inner = &self.0.inner;
        let (told, enabled) = clock::channel(&inner.clock);
        {
            let mut state = inner.state();
            if state.standing == Standing::Enabled {
                return Ok(());
            }
            state.awaited.push(told);
        }
        if enabled.recv_within(within).is_ok() {
            return Ok(());
        }
        match self.standing() {
            Standing::Away => Err(Error::Unreachable),
            Standing::Asking => Err(Error::NotEnabled),
            Standing::Enabled => Ok(()),
        }
    }

    /// The server's zones, by name: none until it's enabled.
    pub fn zones(&self) -> Vec<Zone> {
        self.0.inner.state().zones.all()
    }

    /// The zone `id`, while there is one.
    pub fn zone(&self, id: &str) -> Option<Zone> {
        self.0.inner.state().zones.get(id).cloned()
    }

    /// Begin a session on the zone `id`, which plays what it's given there
    /// in place of what does. What it says comes over the channel.
    pub fn session(&self, zone: &str) -> Result<(Session, Receiver<Event>)> {
        Session::begin(self.clone(), zone)
    }

    pub(crate) fn inner(&self) -> &Inner {
        &self.0.inner
    }

    pub(crate) fn name(&self) -> &str {
        &self.0.inner.extension.name
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.inner.stop.stop();
        // One connected since sees that it's stopped.
        if let Some(channel) = &self.inner.state().channel {
            channel.close();
        }
        self.inner.clock.wake();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// Ask for `name` with `body`, its answers going to `asker`.
    pub(crate) fn ask(&self, name: &str, body: Value, asker: Asker) -> Result<u64> {
        let (id, channel) = {
            let mut state = self.state();
            let channel = state.channel.clone().ok_or(Error::Unreachable)?;
            let id = state.next;
            state.next += 1;
            state.asked.insert(id, asker);
            (id, channel)
        };
        if let Err(err) = channel.send(&Message::request(id, name, body)) {
            self.state().asked.remove(&id);
            return Err(err.into());
        }
        Ok(id)
    }

    /// Ask for `name` with `body`, and wait for the answer, which is to be
    /// `done`: any other is a refusal.
    pub(crate) fn request(&self, name: &str, body: Value, done: &str) -> Result<()> {
        let (answers, answered) = clock::channel(&self.clock);
        let id = self.ask(name, body, Asker::Waits(answers))?;
        match answered.recv_within(ANSWER) {
            Ok(answer) if answer.name == done => Ok(()),
            Ok(answer) => Err(Error::Refused {
                request: name.to_owned(),
                said: answer.name,
            }),
            Err(RecvTimeoutError::Timeout) => {
                self.state().asked.remove(&id);
                Err(Error::Timeout(name.to_owned()))
            }
            Err(RecvTimeoutError::Disconnected) => Err(Error::Unreachable),
        }
    }

    /// The zone `id`, while there is one.
    pub(crate) fn zone(&self, id: &str) -> Option<Zone> {
        self.state().zones.get(id).cloned()
    }

    /// Take what the server said. Whether the connection is of any more
    /// use.
    fn take(&self, message: Message) -> io::Result<bool> {
        if message.verb == Verb::Request {
            let answer = if message.name == PING {
                Message::complete(message.id, "Success", Value::Null)
            } else {
                log::debug!("roon: asked for {}, which isn't here", message.name);
                let error = json!({"error": "unknown service"});
                Message::complete(message.id, "InvalidRequest", error)
            };
            let channel = self.state().channel.clone();
            channel.map_or(Ok(()), |channel| channel.send(&answer))?;
            return Ok(true);
        }
        let last = message.verb == Verb::Complete;
        let asker = {
            let mut state = self.state();
            if last {
                state.asked.remove(&message.id)
            } else {
                state.asked.get(&message.id).cloned()
            }
        };
        let answer = Answer {
            name: message.name,
            body: message.body,
            last,
        };
        match asker {
            Some(Asker::Register) => return Ok(self.registered(&answer)),
            Some(Asker::Zones) => {
                let anew = answer.name == "Subscribed";
                self.state().zones.take(&answer.body, anew);
            }
            Some(Asker::Waits(waits)) => {
                let _ = waits.send(answer);
            }
            Some(Asker::Session(heard)) => {
                // Begun once nobody waits for it any more.
                if let Some(session) = heard.session(&answer) {
                    let session = json!({"session_id": session});
                    let _ = self.ask(crate::session::END, session, Asker::None);
                }
            }
            Some(Asker::Track(heard, track)) => heard.track(track, &answer, self.clock.now()),
            Some(Asker::None) | None => {}
        }
        Ok(true)
    }

    /// The server's answer to being registered with: enabled, or, with no
    /// more to come, refused, which is asked again on another connection.
    fn registered(&self, answer: &Answer) -> bool {
        let token = answer.body["token"].as_str();
        let (true, Some(token)) = (answer.name == "Registered", token) else {
            log::info!("roon: {} says {}", self.server.name, answer.name);
            return !answer.last;
        };
        // Kept by the time it's seen to be enabled.
        let before = self.state().token.replace(token.to_owned());
        if before.as_deref() != Some(token) {
            (self.keep)(token);
        }
        let awaited = {
            let mut state = self.state();
            state.standing = Standing::Enabled;
            mem::take(&mut state.awaited)
        };
        log::info!("roon: enabled in {}", self.server.name);
        if let Err(err) = self.ask(SUBSCRIBE, json!({"subscription_key": 0}), Asker::Zones) {
            log::debug!("roon: {err}");
            return false;
        }
        for awaited in awaited {
            let _ = awaited.send(());
        }
        true
    }

    fn register(&self) -> Result<()> {
        let mut said = json!({
            "extension_id": self.extension.id,
            "display_name": self.extension.name,
            "display_version": self.extension.version,
            "publisher": self.extension.publisher,
            "email": "",
            "required_services": ["com.roonlabs.audioinput:1", "com.roonlabs.transport:2"],
            "optional_services": [],
            "provided_services": ["com.roonlabs.ping:1"],
        });
        if let Some(token) = self.state().token.clone() {
            said["token"] = token.into();
        }
        self.ask(REGISTER, said, Asker::Register).map(drop)
    }

    /// Connect, and stay so till the server is lost, or the client let go
    /// of.
    fn stay_connected(self: &Arc<Self>) -> Result<()> {
        let (channel, reading) = Channel::connect(self.server.address)?;
        {
            let mut state = self.state();
            if self.stop.stopped() {
                return Ok(());
            }
            state.channel = Some(Arc::clone(&channel));
            state.heard = self.clock.now();
        }
        let over = Arc::new(Stop::default());
        let (reader, ends) = (Arc::clone(self), Arc::clone(self));
        let ended = Arc::clone(&over);
        let reads = threads::start(
            "roon reading".into(),
            move || read(&reader, reading),
            move |how: threads::Ended<()>| {
                if let Err(said) = how.how() {
                    log::error!("roon: reading what the server says stopped: {said}");
                }
                ended.stop();
                ends.clock.wake();
            },
        )?;
        let registered = self.register();
        if registered.is_ok() {
            self.now_asking();
            self.wait_for_silence(&over);
        }
        channel.close();
        let _ = reads.join();
        registered
    }

    /// The server was asked to let the extension in, and may have by now.
    fn now_asking(&self) {
        let mut state = self.state();
        if state.standing == Standing::Away {
            state.standing = Standing::Asking;
        }
        for awaited in state.asking.drain(..) {
            let _ = awaited.send(());
        }
    }

    /// Back once the server has said nothing for `SILENCE`, or the
    /// connection is `over`.
    fn wait_for_silence(&self, over: &Stop) {
        loop {
            let silent = self.state().heard + SILENCE;
            if self.clock.wait_until(silent, over) {
                return;
            }
            if self.clock.now() >= self.state().heard + SILENCE {
                log::info!("roon: {} stopped answering", self.server.name);
                return;
            }
        }
    }

    /// The server is lost: nothing asked of it is answered any more, and
    /// its zones are gone.
    fn lose(&self) {
        let asked = {
            let mut state = self.state();
            state.standing = Standing::Away;
            state.channel = None;
            state.zones.clear();
            state.awaited.clear();
            mem::take(&mut state.asked)
        };
        for asker in asked.into_values() {
            if let Asker::Session(heard) = asker {
                heard.gone();
            }
        }
    }
}

/// Keep `inner` connected till it's stopped.
fn run(inner: &Arc<Inner>) {
    while !inner.stop.stopped() {
        if let Err(err) = inner.stay_connected() {
            log::debug!("roon: {}: {err}", inner.server.name);
        }
        inner.lose();
        let again = inner.clock.now() + AGAIN;
        if inner.clock.wait_until(again, &inner.stop) {
            return;
        }
    }
}

/// Take what the server says till it's lost.
fn read(inner: &Inner, mut reading: Reading) {
    loop {
        let more = reading.next().and_then(|message| {
            let Some(message) = message else {
                return Ok(false);
            };
            let now = inner.clock.now();
            inner.state().heard = now;
            inner.take(message)
        });
        match more {
            Ok(true) => {}
            Ok(false) => return,
            Err(err) => return log::debug!("roon: {err}"),
        }
    }
}

#[cfg(test)]
#[path = "tests/client.rs"]
mod tests;
