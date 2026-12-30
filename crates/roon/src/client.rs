//! A connection to a server as an extension.
//!
//! The client registers the extension, and the user allows it once in the
//! settings of Roon. After that, the server reports its zones each time that
//! they change.
//!
//! One thread keeps the connection open, and connects again when it is lost. A
//! second thread reads from it. Each request waits for its answer, which has
//! the same number.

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

/// The description of an extension, which Roon shows in its settings.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Extension {
    /// A unique name in reverse domain order, such as `com.example.player`.
    /// The server recognizes the extension by this value.
    pub id: String,
    /// The name of the extension.
    pub name: String,
    /// The version of the extension.
    pub version: String,
    /// The name of the person or company that publishes the extension.
    pub publisher: String,
}

/// The state of the connection to a server.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Standing {
    /// There is no connection. The client continues to try.
    Away,
    /// The client is connected, but the user has not enabled the extension in
    /// Roon.
    Asking,
    /// The extension is enabled. The client knows the zones and can start
    /// sessions.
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
    /// Called as its standing or its zones changed.
    changed: Box<dyn Fn() + Send + Sync>,
    stop: Stop,
}

/// A client's threads, ended with the last of its clones.
struct Running {
    inner: Arc<Inner>,
    thread: Option<JoinHandle<()>>,
}

/// A connection to a server, which the client opens again when it is lost.
///
/// All clones share one connection. It closes when the last clone is dropped.
#[derive(Clone)]
pub struct Client(Arc<Running>);

impl Client {
    /// Starts to connect to `server` as `extension`, and returns immediately.
    ///
    /// The server gives the extension a token, which identifies it later. Pass
    /// the stored token of an earlier connection as `token`, so that the user
    /// does not have to enable the extension again. The client calls `keep`
    /// with each new token, so that you can store it. It calls `changed` each
    /// time that [`standing`](Self::standing) or [`zones`](Self::zones)
    /// changed.
    ///
    /// # Errors
    ///
    /// Returns an error if the connection thread cannot start.
    pub fn start(
        server: Server,
        extension: Extension,
        token: Option<String>,
        keep: impl Fn(&str) + Send + Sync + 'static,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self> {
        Self::start_with_clock(server, extension, token, keep, changed, Clock::system())
    }

    /// Starts to connect in the same way as [`start`](Self::start), but
    /// measures time with `clock`.
    ///
    /// The clock controls how long the server can stay silent, when the client
    /// connects again, and how long the wait methods wait.
    ///
    /// # Errors
    ///
    /// Returns an error if the connection thread cannot start.
    pub fn start_with_clock(
        server: Server,
        extension: Extension,
        token: Option<String>,
        keep: impl Fn(&str) + Send + Sync + 'static,
        changed: impl Fn() + Send + Sync + 'static,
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
            changed: Box::new(changed),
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

    /// Returns the server that was passed to [`start`](Self::start).
    pub fn server(&self) -> &Server {
        &self.0.inner.server
    }

    /// Returns the current state of the connection.
    pub fn standing(&self) -> Standing {
        self.0.inner.state().standing
    }

    /// Waits until the client is connected and Roon lists the extension in its
    /// settings.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Unreachable`] if this does not happen within the time
    /// `within`.
    pub fn wait_until_connected(&self, within: Duration) -> Result<()> {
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

    /// Waits until the user enables the extension.
    ///
    /// # Errors
    ///
    /// If this does not happen within the time `within`, returns
    /// [`Error::NotEnabled`]. Returns [`Error::Unreachable`] if there is no
    /// connection.
    pub fn wait_until_enabled(&self, within: Duration) -> Result<()> {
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

    /// Returns the zones of the server, sorted by name. The list is empty
    /// until the extension is enabled.
    pub fn zones(&self) -> Vec<Zone> {
        self.0.inner.state().zones.all()
    }

    /// Returns the zone with this `id`, if it exists now.
    pub fn zone(&self, id: &str) -> Option<Zone> {
        self.0.inner.state().zones.get(id).cloned()
    }

    /// Starts a session on the zone with the id `zone`.
    ///
    /// The session replaces what the zone plays now. The receiver gets an
    /// [`Event`] each time that something changes.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no connection, if the server refuses, or
    /// if it does not answer in time.
    pub fn start_session(&self, zone: &str) -> Result<(Session, Receiver<Event>)> {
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
                let changed = self.state().zones.take(&answer.body, anew);
                if changed {
                    (self.changed)();
                }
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
        (self.changed)();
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
        let asking = {
            let mut state = self.state();
            if state.standing == Standing::Away {
                state.standing = Standing::Asking;
            }
            mem::take(&mut state.asking)
        };
        (self.changed)();
        for awaited in asking {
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
        let (before, asked) = {
            let mut state = self.state();
            let before = mem::replace(&mut state.standing, Standing::Away);
            state.channel = None;
            state.zones.clear();
            state.awaited.clear();
            (before, mem::take(&mut state.asked))
        };
        if before != Standing::Away {
            (self.changed)();
        }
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
