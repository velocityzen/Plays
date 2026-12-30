//! A connection to a server as an extension.
//!
//! The client registers the extension, and the user allows it once in the
//! settings of Roon. After that, the server reports its zones each time that
//! they change.
//!
//! One thread has the connection, and connects again when it is lost. It also
//! has everything that belongs to the connection, such as the requests that
//! wait for an answer. Other threads give it orders, and it reports with
//! events.

use std::collections::HashMap;
use std::io;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use network::clock::{self, Clock};
use network::duplex::{Orders, Poller};
use network::events::{Events, Receiver, events};
use serde_json::{Value, json};

use crate::channel::{Came, Channel};
use crate::error::{Error, Result};
use crate::moo::{Message, Verb};
use crate::session::{Heard, Session, Track};
use crate::sood::Server;
use crate::zones::{Output, Zone, Zones};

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
#[derive(Clone, PartialEq, Debug)]
pub enum Standing {
    /// There is no connection. The client continues to try.
    Away,
    /// The client is connected, but the user has not enabled the extension in
    /// Roon.
    Asking,
    /// The extension is enabled, and the client can start sessions. Contains
    /// the zones of the server, sorted by name.
    Enabled(Vec<Zone>),
}

/// A change that a client reports.
#[derive(Clone, PartialEq, Debug)]
pub enum ClientEvent {
    /// The server gave the extension a new token. Store it, and pass it to the
    /// next client of this server.
    Token(String),
    /// The state of the connection changed, or the zones did. A client starts
    /// as [`Standing::Away`].
    Standing(Standing),
}

/// An answer to a request.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Answer {
    pub(crate) name: String,
    pub(crate) body: Value,
    /// Whether no more come.
    pub(crate) last: bool,
    /// When it came.
    pub(crate) at: Instant,
}

impl Answer {
    /// What the server names the session that it began, where it says so.
    pub(crate) fn began(&self) -> Option<String> {
        let session = self.body["session_id"].as_str()?;
        (self.name == "SessionBegan").then(|| session.to_owned())
    }
}

/// Who a request's answers go to.
pub(crate) enum Asker {
    /// Whoever waits for the one there is, till then.
    Waits(clock::Sender<Answer>, Instant),
    Register,
    Zones,
    /// The session it began, till that's over.
    Session(Listener),
    /// The session that plays the track, till that's over.
    Track(Events<Heard>, Track),
    /// No one.
    None,
}

/// A session, as the client's thread has it. Let go of, as its server is
/// lost, it hears no more.
pub(crate) struct Listener {
    zone: String,
    /// The outputs of its zone that it was told last.
    outputs: Vec<Output>,
    heard: Events<Heard>,
}

impl Listener {
    pub(crate) fn new(zone: &str, heard: Events<Heard>) -> Self {
        Self {
            zone: zone.to_owned(),
            outputs: Vec::new(),
            heard,
        }
    }

    /// Tell it the outputs of its zone, if they aren't what they were.
    fn show(&mut self, zones: &Zones) {
        let zone = zones.get(&self.zone);
        let outputs = zone.map(|zone| zone.outputs.clone()).unwrap_or_default();
        if outputs != self.outputs {
            self.outputs.clone_from(&outputs);
            let is_outdated = |older: &Heard| matches!(older, Heard::Outputs(_));
            if !(self.heard).replace(Heard::Outputs(outputs), is_outdated) {
                self.heard.end();
            }
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.heard.end();
    }
}

/// How far a client is, for who waits for it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Reached {
    /// The server was asked to let it in.
    Asking,
    Enabled,
}

/// What a client's thread is told to do.
enum Order {
    /// Ask for `name` with `body`, its answers going to `asker`: let go of
    /// where there's no server to ask.
    Ask {
        name: &'static str,
        body: Value,
        asker: Asker,
    },
    /// Say how far it is, and gets, till the server is lost. While it waits
    /// to connect again, that's done at once.
    Follow(clock::Sender<Reached>),
    /// Leave the server, once it has what it was asked before.
    Stop,
}

/// A client's thread, ended with the last of its clones.
struct Running {
    server: Server,
    name: String,
    clock: Clock,
    orders: Orders<Order>,
    thread: Option<JoinHandle<()>>,
}

/// A connection to a server, which the client opens again when it is lost.
///
/// All clones share one connection. It closes when the last clone is dropped,
/// and when the sessions that they started are over.
#[derive(Clone)]
pub struct Client(Arc<Running>);

impl Client {
    /// Starts to connect to `server` as `extension`, and returns immediately.
    ///
    /// The server gives the extension a token, which identifies it later. Pass
    /// the stored token of an earlier connection as `token`, so that the user
    /// does not have to enable the extension again. The receiver gets a
    /// [`ClientEvent`] each time that something changes.
    ///
    /// # Errors
    ///
    /// Returns an error if the connection thread cannot start.
    pub fn start(
        server: Server,
        extension: Extension,
        token: Option<String>,
    ) -> Result<(Self, Receiver<ClientEvent>)> {
        Self::start_with_clock(server, extension, token, Clock::system())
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
        clock: Clock,
    ) -> Result<(Self, Receiver<ClientEvent>)> {
        let poller = Poller::new(&clock)?;
        let (orders, taken) = poller.orders();
        let (says, said) = events();
        let name = extension.name.clone();
        let mut keeper = Keeper {
            server: server.clone(),
            extension,
            token,
            events: says,
            orders: taken,
            poller,
            followers: Vec::new(),
        };
        let thread = thread::Builder::new()
            .name("roon client".into())
            .spawn(move || keeper.run())?;
        let client = Self(Arc::new(Running {
            server,
            name,
            clock,
            orders,
            thread: Some(thread),
        }));
        Ok((client, said))
    }

    /// Returns the server that was passed to [`start`](Self::start).
    pub fn server(&self) -> &Server {
        &self.0.server
    }

    /// Waits until the client is connected and Roon lists the extension in its
    /// settings. A client that lost its server connects again at once.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Unreachable`] if the server cannot be reached, or if
    /// this does not happen within the time `within`.
    pub fn wait_until_connected(&self, within: Duration) -> Result<()> {
        self.wait_until(Reached::Asking, within)
    }

    /// Waits until the user enables the extension. A client that lost its
    /// server connects again at once.
    ///
    /// # Errors
    ///
    /// If this does not happen within the time `within`, returns
    /// [`Error::NotEnabled`]. Returns [`Error::Unreachable`] if the server
    /// cannot be reached.
    pub fn wait_until_enabled(&self, within: Duration) -> Result<()> {
        self.wait_until(Reached::Enabled, within)
    }

    fn wait_until(&self, wanted: Reached, within: Duration) -> Result<()> {
        let (reaches, reached) = clock::channel(&self.0.clock);
        self.order(Order::Follow(reaches))?;
        let until = self.0.clock.now() + within;
        let mut last = None;
        loop {
            let now = self.0.clock.now();
            let left = until.saturating_duration_since(now);
            match reached.recv_within_from(now, left) {
                Ok(now) if now == wanted || now == Reached::Enabled => return Ok(()),
                Ok(now) => last = Some(now),
                Err(RecvTimeoutError::Timeout) if last.is_some() => return Err(Error::NotEnabled),
                Err(_) => return Err(Error::Unreachable),
            }
        }
    }

    /// Starts a session on the zone with the id `zone`.
    ///
    /// The session replaces what the zone plays now. It is a stream of its
    /// events.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no connection, if the server refuses, or
    /// if it does not answer in time.
    pub fn start_session(&self, zone: &str) -> Result<Session> {
        Session::begin(self.clone(), zone)
    }

    /// Ask for `name` with `body`, its answers going to `asker`, which is
    /// let go of where there's no server to ask.
    pub(crate) fn ask(&self, name: &'static str, body: Value, asker: Asker) -> Result<()> {
        self.order(Order::Ask { name, body, asker })
    }

    /// Ask for `name` with `body`, and wait for the answer, which is to be
    /// `done`: any other is a refusal.
    pub(crate) fn request(&self, name: &'static str, body: Value, done: &str) -> Result<()> {
        let (answers, answered) = clock::channel(&self.0.clock);
        let from = self.0.clock.now();
        self.ask(name, body, Asker::Waits(answers, from + ANSWER))?;
        match answered.recv_within_from(from, ANSWER) {
            Ok(answer) if answer.name == done => Ok(()),
            Ok(answer) => Err(Error::Refused {
                request: name.to_owned(),
                said: answer.name,
            }),
            Err(RecvTimeoutError::Timeout) => Err(Error::Timeout(name.to_owned())),
            Err(RecvTimeoutError::Disconnected) => Err(Error::Unreachable),
        }
    }

    fn order(&self, order: Order) -> Result<()> {
        self.0.orders.give(order).map_err(|_| Error::Unreachable)
    }

    pub(crate) fn clock(&self) -> &Clock {
        &self.0.clock
    }

    pub(crate) fn name(&self) -> &str {
        &self.0.name
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.orders.give(Order::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Why a client's thread left a connection.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Left {
    /// The server is lost, or of no use, so it's connected to again.
    Lost,
    /// The client is let go of.
    Stopped,
}

/// What a client's thread has, connected or not.
struct Keeper {
    server: Server,
    extension: Extension,
    /// What the server gave to be known by again.
    token: Option<String>,
    events: Events<ClientEvent>,
    orders: mpsc::Receiver<Order>,
    poller: Poller,
    /// Told how far it gets, till the server is lost.
    followers: Vec<clock::Sender<Reached>>,
}

impl Keeper {
    /// Stay connected till the client is let go of.
    fn run(&mut self) {
        loop {
            let left = self.stay_connected().unwrap_or_else(|err| {
                log::debug!("roon: {}: {err}", self.server.name);
                Left::Lost
            });
            self.followers.clear();
            if left == Left::Stopped || self.rest() == Left::Stopped {
                return;
            }
        }
    }

    /// Wait to connect again, till it's time or someone waits for it.
    fn rest(&mut self) -> Left {
        let again = self.poller.clock().now() + AGAIN;
        loop {
            while let Ok(order) = self.orders.try_recv() {
                match order {
                    Order::Stop => return Left::Stopped,
                    Order::Follow(follower) => self.followers.push(follower),
                    Order::Ask { .. } => {}
                }
            }
            if !self.followers.is_empty() || self.poller.clock().now() >= again {
                return Left::Lost;
            }
            if let Err(err) = self.poller.wait(Some(again)) {
                log::error!("roon: can't wait for {}: {err}", self.server.name);
                return Left::Stopped;
            }
        }
    }

    /// Connect, and stay so till the server is lost, or the client let go
    /// of.
    fn stay_connected(&mut self) -> io::Result<Left> {
        let channel = Channel::connect(self.server.address, &self.poller)?;
        let mut connected = Connected {
            channel,
            asked: HashMap::new(),
            next: 0,
            zones: Zones::default(),
            reached: Reached::Asking,
            keeper: self,
        };
        connected.register();
        let left = connected.serve();
        // Told by the time that what was asked is let go of.
        connected.keeper.tell(Standing::Away);
        left
    }

    fn tell(&self, standing: Standing) {
        let is_outdated = |older: &ClientEvent| matches!(older, ClientEvent::Standing(_));
        (self.events).replace(ClientEvent::Standing(standing), is_outdated);
    }

    /// Tell those who wait how far it is.
    fn tell_followers(&mut self, reached: Reached) {
        (self.followers).retain(|follower| follower.send(reached).is_ok());
    }
}

/// What a client's thread has of one connection.
struct Connected<'a> {
    channel: Channel,
    /// What was asked, by its id, until its last answer.
    asked: HashMap<u64, Asker>,
    /// The next request's id.
    next: u64,
    zones: Zones,
    reached: Reached,
    keeper: &'a mut Keeper,
}

impl Connected<'_> {
    fn register(&mut self) {
        let extension = &self.keeper.extension;
        let mut said = json!({
            "extension_id": extension.id,
            "display_name": extension.name,
            "display_version": extension.version,
            "publisher": extension.publisher,
            "email": "",
            "required_services": ["com.roonlabs.audioinput:1", "com.roonlabs.transport:2"],
            "optional_services": [],
            "provided_services": ["com.roonlabs.ping:1"],
        });
        if let Some(token) = &self.keeper.token {
            said["token"] = token.as_str().into();
        }
        self.ask(REGISTER, said, Asker::Register);
        self.reach(Reached::Asking, Standing::Asking);
    }

    /// Do what's ordered, and take what the server says, till it's lost or
    /// has said nothing for `SILENCE`, or the client is let go of.
    fn serve(&mut self) -> io::Result<Left> {
        let mut silent = self.now() + SILENCE;
        loop {
            while let Ok(order) = self.keeper.orders.try_recv() {
                match order {
                    Order::Stop => {
                        if let Err(err) = self.finish() {
                            log::debug!("roon: leaving: {err}");
                        }
                        return Ok(Left::Stopped);
                    }
                    Order::Follow(follower) => {
                        if follower.send(self.reached).is_ok() {
                            self.keeper.followers.push(follower);
                        }
                    }
                    Order::Ask { name, body, asker } => self.ask(name, body, asker),
                }
            }
            let now = self.now();
            match self.channel.next(now)? {
                Came::Message(message) => {
                    silent = now + SILENCE;
                    if !self.take(message, now) {
                        return Ok(Left::Lost);
                    }
                    continue;
                }
                Came::Closed => return Ok(Left::Lost),
                Came::Nothing => {}
            }
            if now >= silent {
                log::info!("roon: {} stopped answering", self.keeper.server.name);
                return Ok(Left::Lost);
            }
            let until = self.channel.deadline().into_iter().chain([silent]).min();
            self.keeper.poller.wait(until)?;
        }
    }

    /// Have the server take all that it was asked.
    fn finish(&mut self) -> io::Result<()> {
        while !self.channel.flush(self.now())? {
            self.keeper.poller.wait(self.channel.deadline())?;
        }
        Ok(())
    }

    fn now(&self) -> Instant {
        self.keeper.poller.clock().now()
    }

    /// Ask for `name` with `body`, its answers going to `asker`.
    fn ask(&mut self, name: &str, body: Value, mut asker: Asker) {
        // An answer nobody waits for any more isn't either.
        let now = self.now();
        (self.asked).retain(|_, asker| !matches!(asker, Asker::Waits(_, until) if *until <= now));
        if let Asker::Session(listener) = &mut asker {
            listener.show(&self.zones);
        }
        let id = self.next;
        self.next += 1;
        self.asked.insert(id, asker);
        self.channel.send(&Message::request(id, name, body));
    }

    /// It's this far now, which is told as `standing`.
    fn reach(&mut self, reached: Reached, standing: Standing) {
        self.reached = reached;
        self.keeper.tell(standing);
        self.keeper.tell_followers(reached);
    }

    /// Take what the server said `at`. Whether the connection is of any more
    /// use.
    fn take(&mut self, message: Message, at: Instant) -> bool {
        if message.verb == Verb::Request {
            let answer = if message.name == PING {
                Message::complete(message.id, "Success", Value::Null)
            } else {
                log::debug!("roon: asked for {}, which isn't here", message.name);
                let error = json!({"error": "unknown service"});
                Message::complete(message.id, "InvalidRequest", error)
            };
            self.channel.send(&answer);
            return true;
        }
        let last = message.verb == Verb::Complete;
        let answer = Answer {
            name: message.name,
            body: message.body,
            last,
            at,
        };
        let Some(asker) = self.asked.remove(&message.id) else {
            return true;
        };
        let mut goes_on = true;
        match &asker {
            Asker::Register => goes_on = self.registered(&answer),
            Asker::Zones => goes_on = self.zones_said(&answer),
            Asker::Waits(waits, _) => drop(waits.send(answer)),
            Asker::Session(listener) => self.tell_session(&listener.heard, answer),
            Asker::Track(heard, track) => {
                let (track, is_time) = (*track, answer.name == "Time");
                // Where it was before is of no more use.
                let is_outdated = |older: &Heard| {
                    matches!(older, Heard::Track(of, before)
                    if is_time && *of == track && before.name == "Time")
                };
                if !heard.replace(Heard::Track(track, answer), is_outdated) {
                    heard.end();
                }
            }
            Asker::None => {}
        }
        // There's more to come.
        if !last {
            self.asked.insert(message.id, asker);
        }
        goes_on
    }

    /// Pass on what the server says of a session: one that began, and that
    /// nobody has any more, is ended.
    fn tell_session(&mut self, heard: &Events<Heard>, answer: Answer) {
        let began = answer.began();
        if heard.send(Heard::Session(answer)) {
            return;
        }
        // One so far behind that no more fits hears no more, which ends it.
        heard.end();
        if let Some(session) = began {
            let session = json!({"session_id": session});
            self.ask(crate::session::END, session, Asker::None);
        }
    }

    /// The server's answer to being registered with: enabled, or, with no
    /// more to come, refused, which is asked again on another connection.
    fn registered(&mut self, answer: &Answer) -> bool {
        let token = answer.body["token"].as_str();
        let (true, Some(token)) = (answer.name == "Registered", token) else {
            log::info!("roon: {} says {}", self.keeper.server.name, answer.name);
            return !answer.last;
        };
        let token = token.to_owned();
        // Told before it's told to be enabled.
        if self.keeper.token.as_ref() != Some(&token) {
            self.keeper.token = Some(token.clone());
            let is_outdated = |older: &ClientEvent| matches!(older, ClientEvent::Token(_));
            (self.keeper.events).replace(ClientEvent::Token(token), is_outdated);
        }
        log::info!("roon: enabled in {}", self.keeper.server.name);
        self.ask(SUBSCRIBE, json!({"subscription_key": 0}), Asker::Zones);
        true
    }

    /// The server's zones, all of them or as they change. It's enabled once
    /// they're known.
    fn zones_said(&mut self, answer: &Answer) -> bool {
        if answer.last {
            log::info!("roon: {} says {}", self.keeper.server.name, answer.name);
            return false;
        }
        let anew = answer.name == "Subscribed";
        if self.zones.take(&answer.body, anew) {
            for asker in self.asked.values_mut() {
                if let Asker::Session(listener) = asker {
                    listener.show(&self.zones);
                }
            }
            self.reach(Reached::Enabled, Standing::Enabled(self.zones.all()));
        }
        true
    }
}

#[cfg(test)]
#[path = "tests/client.rs"]
mod tests;
