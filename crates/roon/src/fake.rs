//! A Roon Server for tests, which runs in the same process.
//!
//! It answers queries, reports the zones that you give it, and records each
//! request. It plays no sound. A test tells it when a track starts, moves or
//! ends.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};

use network::clock::Clock;
use network::duplex::{Orders, Poller};
use network::listening::{Connections, Limits, Listening, Taken};
use network::sync::{Changing, Stop, Watched};
use serde_json::{Value, json};

use crate::channel::{Came, Channel};
use crate::moo::{Message, Verb};
use crate::sood::{self, Server};
use crate::websocket;

/// The token that the server gives to an extension.
pub const TOKEN: &str = "fake-token";
/// The id of the zone that the server has at the start.
pub const ZONE: &str = "fake-zone";
/// The id of the output of [`ZONE`].
pub const OUTPUT: &str = "fake-output";

/// A request that the server received.
#[derive(Clone, PartialEq, Debug)]
pub struct Asked {
    /// The name of the request without its service, such as `play`.
    pub name: String,
    /// The body of the request.
    pub body: Value,
}

/// A track that the server received.
#[derive(Clone, PartialEq, Debug)]
pub struct Given {
    /// The request that gave it, which what it does is said to.
    request: u64,
    /// The address of the audio.
    pub url: String,
    /// The body of the request.
    pub body: Value,
}

/// How the server responds to requests.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Manners {
    /// The server answers normally.
    Answers,
    /// The server does not answer, like a server that hangs.
    Silent,
    /// The server refuses each request.
    Refuses,
}

/// What the server is to say, for the thread that has the connection.
enum Say {
    Message(Message),
    Ping,
    /// Close the connection, once all before is sent.
    Close,
}

/// The connection that the server talks to, by its number.
struct Outgoing {
    number: usize,
    says: Orders<Say>,
}

/// The state of the server and the requests that it received.
pub struct State {
    /// The requests that the server received, in order.
    pub asked: Vec<Asked>,
    /// Whether the user has enabled the extension.
    pub enabled: bool,
    /// How the server responds to requests.
    pub manners: Manners,
    /// The zones, in the form that the server sends them.
    pub zones: Vec<Value>,
    /// The current track.
    pub playing: Option<Given>,
    /// The track to play after the current one.
    pub next: Option<Given>,
    /// What it was asked while silent, by the requests' ids.
    unanswered: Vec<(u64, Asked)>,
    /// The duration that the server reports for each track, in milliseconds.
    pub length: u64,
    /// The number of search queries that the server received.
    pub queries: usize,
    /// The number of connections that are closed.
    pub ended: usize,
    /// How many there were.
    accepted: usize,
    connection: Option<Outgoing>,
    /// The requests answered as things change.
    register: Option<u64>,
    subscribed: Option<u64>,
    sessions: Vec<Begun>,
}

/// A session that is on.
struct Begun {
    /// The request that began it.
    request: u64,
    zone: Value,
}

impl Begun {
    /// What the server names it.
    fn name(&self) -> String {
        format!("fake-session-{}", self.request)
    }
}

impl State {
    /// Returns the bodies of all requests with this `name`.
    pub fn asked(&self, name: &str) -> Vec<&Value> {
        self.asked
            .iter()
            .filter(|asked| asked.name == name)
            .map(|asked| &asked.body)
            .collect()
    }

    fn send(&self, say: Say) {
        if let Some(connection) = &self.connection {
            let _ = connection.says.give(say);
        }
    }

    fn say(&self, id: u64, name: &str, body: Value) {
        self.send(Say::Message(Message::new(Verb::Continue, name, id, body)));
    }

    fn finish(&self, id: u64, name: &str) {
        self.send(Say::Message(Message::complete(id, name, Value::Null)));
    }

    /// Let the extension in, if it's enabled and asks to be.
    fn let_in(&mut self) {
        if let Some(id) = self.register.filter(|_| self.enabled) {
            let body = json!({"core_id": "fake-core", "token": TOKEN, "provided_services": []});
            self.say(id, "Registered", body);
        }
    }

    /// Say what `given` does.
    fn say_of(&self, given: &Given, name: &str) {
        let body = match name {
            "Playing" => json!({"length_ms": self.length}),
            _ => Value::Null,
        };
        self.say(given.request, name, body);
    }

    /// Where the session that `asked` names is among those that are on.
    fn session_of(&self, asked: &Value) -> Option<usize> {
        (self.sessions.iter()).position(|session| asked["session_id"] == session.name())
    }

    /// End the session at `index`, and what it plays.
    fn end_session(&mut self, index: usize) {
        let session = self.sessions.remove(index);
        let name = session.name();
        let its = |given: &mut Given| given.body["session_id"] == name;
        if let Some(playing) = self.playing.take_if(its) {
            self.finish(playing.request, "StoppedUser");
        }
        if let Some(next) = self.next.take_if(its) {
            self.finish(next.request, "Cleared");
        }
        self.finish(session.request, "SessionEnded");
    }

    /// Do `asked` for, as its request `id`.
    fn answer(&mut self, id: u64, asked: &Asked) {
        let body = &asked.body;
        match asked.name.as_str() {
            _ if self.manners == Manners::Refuses => self.finish(id, "Refused"),
            "register" => {
                self.register = Some(id);
                self.enabled |= body["token"] == TOKEN;
                self.let_in();
            }
            "subscribe_zones" => {
                self.subscribed = Some(id);
                self.say(id, "Subscribed", json!({"zones": self.zones}));
            }
            "begin_session" => {
                let zone = &body["zone_id"];
                if !self.zones.iter().any(|known| known["zone_id"] == *zone) {
                    return self.finish(id, "ZoneNotFound");
                }
                // A zone has one session at a time.
                if let Some(before) = (self.sessions.iter()).position(|on| on.zone == *zone) {
                    self.end_session(before);
                }
                let session = Begun {
                    request: id,
                    zone: zone.clone(),
                };
                self.say(id, "SessionBegan", json!({"session_id": session.name()}));
                self.sessions.push(session);
            }
            "play" | "clear" if self.session_of(body).is_none() => {
                self.finish(id, "SessionNotFound");
            }
            "end_session" => match self.session_of(body) {
                Some(session) => {
                    self.end_session(session);
                    self.finish(id, "SessionEnded");
                }
                None => self.finish(id, "SessionNotFound"),
            },
            "play" => {
                let given = Given {
                    request: id,
                    url: body["media_url"].as_str().unwrap_or_default().to_owned(),
                    body: body.clone(),
                };
                if body["slot"] == "queue" {
                    self.next = Some(given);
                } else if let Some(before) = self.playing.replace(given) {
                    self.finish(before.request, "Cleared");
                }
            }
            "clear" => {
                if let Some(next) = self.next.take() {
                    self.finish(next.request, "Cleared");
                }
                self.finish(id, "Success");
            }
            "control" => {
                if let Some(playing) = &self.playing {
                    let does = if body["control"] == "pause" {
                        "Paused"
                    } else {
                        "Playing"
                    };
                    self.say_of(playing, does);
                }
                self.finish(id, "Success");
            }
            "change_volume" | "mute" => {
                self.set_volume(body);
                self.finish(id, "Success");
                self.tell_zones();
            }
            "seek" => self.finish(id, "Success"),
            _ => self.finish(id, "InvalidRequest"),
        }
    }

    fn set_volume(&mut self, body: &Value) {
        let zones = self.zones.iter_mut();
        let outputs = zones.filter_map(|zone| zone["outputs"].as_array_mut());
        for output in outputs.flatten() {
            if output["output_id"] != body["output_id"] {
                continue;
            }
            match body["how"].as_str() {
                Some("mute") => output["volume"]["is_muted"] = true.into(),
                Some("unmute") => output["volume"]["is_muted"] = false.into(),
                _ => output["volume"]["value"] = body["value"].clone(),
            }
        }
    }

    fn tell_zones(&self) {
        if let Some(id) = self.subscribed {
            self.say(id, "Changed", json!({"zones_changed": self.zones}));
        }
    }
}

/// Its state, which those waiting on it look at again as it changes.
type Pretend = Watched<State>;

/// A Roon Server for tests.
///
/// The server stops when this value is dropped.
pub struct FakeServer {
    server: Server,
    state: Arc<Pretend>,
    /// None once it's gone.
    listening: Option<Listening>,
    answers: Option<JoinHandle<()>>,
    queried: SocketAddr,
    stop: Arc<Stop>,
}

/// Builds a zone in the form that the server sends it.
///
/// The zone has one output with the id `output`. Its volume is on a scale from
/// 0 to 100, and the highest allowed volume is 50.
pub fn zone(id: &str, name: &str, output: &str, volume: f64) -> Value {
    json!({
        "zone_id": id,
        "display_name": name,
        "state": "stopped",
        "outputs": [{
            "output_id": output,
            "zone_id": id,
            "display_name": name,
            "volume": {
                "type": "number",
                "min": 0,
                "max": 100,
                "value": volume,
                "step": 1,
                "is_muted": false,
                "hard_limit_min": 0,
                "hard_limit_max": 100,
                "soft_limit": 50,
            },
        }],
    })
}

impl FakeServer {
    /// Starts a server with one zone, where the user has not enabled the
    /// extension.
    ///
    /// # Panics
    ///
    /// Panics if the server cannot open its sockets.
    pub fn start() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let state = Arc::new(Watched::new(State {
            asked: Vec::new(),
            enabled: false,
            manners: Manners::Answers,
            zones: vec![zone(ZONE, "Living Room", OUTPUT, 20.0)],
            playing: None,
            next: None,
            unanswered: Vec::new(),
            length: 60_000,
            queries: 0,
            ended: 0,
            accepted: 0,
            connection: None,
            register: None,
            subscribed: None,
            sessions: Vec::new(),
        }));
        let connections = Connections::new(Limits {
            all: 8,
            from_one: 8,
        });
        let serving = Arc::clone(&state);
        let listening = Listening::start(
            (Ipv4Addr::LOCALHOST, 0).into(),
            "fake roon",
            (connections, Clock::system()),
            |_| true,
            move |taken: Taken| serve(&serving, &taken),
        )
        .expect("a thread for the fake");
        let server = Server {
            id: format!("fake-server-{number}"),
            name: "Fake Server".into(),
            version: "2.0 (build 1)".into(),
            address: listening.address(),
        };
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port for the fake");
        let queried = socket.local_addr().expect("the fake's port");
        let stop = Arc::new(Stop::default());
        let (stopped, answering) = (Arc::clone(&stop), server.clone());
        let counting = Arc::clone(&state);
        let answers =
            thread::spawn(move || answer_queries(&socket, &answering, &counting, &stopped));
        Self {
            server,
            state,
            listening: Some(listening),
            answers: Some(answers),
            queried,
            stop,
        }
    }

    /// Starts a server with one zone, where the user has enabled the
    /// extension.
    pub fn enabled() -> Self {
        let fake = Self::start();
        fake.state().enabled = true;
        fake
    }

    /// Returns the server as a [`Browser`](crate::Browser) finds it.
    pub fn server(&self) -> Server {
        self.server.clone()
    }

    /// Returns the address where the server answers search queries.
    pub fn queried_at(&self) -> SocketAddr {
        self.queried
    }

    /// Locks the state and returns it.
    ///
    /// When the lock is released, each thread that waits in
    /// [`wait_for`](Self::wait_for) looks at the state again.
    pub fn state(&self) -> Changing<'_, State> {
        self.state.lock()
    }

    /// Waits until `done` returns `true` for the state.
    ///
    /// There is no time limit. The result is always `true`, so a test can pass
    /// it to `assert!`.
    pub fn wait_for(&self, done: impl Fn(&State) -> bool) -> bool {
        drop(self.state.wait_until(done));
        true
    }

    /// Enables the extension, as the user does in the settings of Roon.
    pub fn enable(&self) {
        let mut state = self.state();
        state.enabled = true;
        state.let_in();
    }

    /// Answers the requests that arrived while the server was
    /// [`Silent`](Manners::Silent).
    pub fn answer_at_last(&self) {
        let mut state = self.state();
        state.manners = Manners::Answers;
        for (id, asked) in std::mem::take(&mut state.unanswered) {
            state.answer(id, &asked);
        }
    }

    /// Reports that the current track plays.
    pub fn report_playing(&self) {
        self.say("Playing");
    }

    /// Reports that the current track is at this position, in seconds.
    pub fn report_position(&self, seconds: u64) {
        let state = self.state();
        if let Some(playing) = &state.playing {
            let body = json!({"seek_position_ms": seconds * 1000});
            state.say(playing.request, "Time", body);
        }
    }

    /// Sends the message `name` about the current track, which continues to
    /// play.
    pub fn say(&self, name: &str) {
        let state = self.state();
        if let Some(playing) = &state.playing {
            state.say_of(playing, name);
        }
    }

    /// Ends the current track with the message `name`.
    pub fn finish(&self, name: &str) {
        let mut state = self.state();
        if let Some(playing) = state.playing.take() {
            state.finish(playing.request, name);
        }
    }

    /// Ends the current track and starts the next one.
    ///
    /// # Panics
    ///
    /// Panics if there is no next track.
    pub fn start_next(&self) {
        let mut state = self.state();
        let next = state.next.take().expect("something to go on to");
        if let Some(playing) = state.playing.replace(next) {
            state.finish(playing.request, "OnToNext");
        }
        if let Some(playing) = &state.playing {
            // Its length comes a moment later.
            state.say(playing.request, "Playing", Value::Null);
            state.say_of(playing, "Playing");
        }
    }

    /// Ends the current track and discards the next one without playing it. A
    /// server does this when the next track has a different sample rate or bit
    /// depth.
    pub fn discard_next(&self) {
        let mut state = self.state();
        let over = [state.playing.take(), state.next.take()];
        for given in over.into_iter().flatten() {
            state.finish(given.request, "EndedNaturally");
        }
    }

    /// Ends the session that began last with the message `name`.
    pub fn finish_session(&self, name: &str) {
        let mut state = self.state();
        if let Some(session) = state.sessions.pop() {
            state.finish(session.request, name);
        }
    }

    /// Replaces all zones with `zones`.
    pub fn set_zones(&self, zones: Vec<Value>) {
        let mut state = self.state();
        let before = std::mem::replace(&mut state.zones, zones);
        if let Some(id) = state.subscribed {
            let gone: Vec<&Value> = before.iter().map(|zone| &zone["zone_id"]).collect();
            let body = json!({"zones_removed": gone, "zones_added": state.zones});
            state.say(id, "Changed", body);
        }
    }

    /// Sends the request `name` to the extension.
    pub fn ask(&self, name: &str) {
        let state = self.state();
        state.send(Say::Message(Message::request(7, name, Value::Null)));
    }

    /// Sends a WebSocket ping to the extension.
    pub fn ping(&self) {
        self.state().send(Say::Ping);
    }

    /// Removes the server from the network. It closes its connection and
    /// accepts no new ones.
    pub fn go_away(&mut self) {
        self.listening = None;
    }

    /// Closes the connection, as a server does when it restarts.
    pub fn drop_connection(&self) {
        let mut state = self.state();
        state.send(Say::Close);
        state.connection = None;
    }
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.stop.stop();
        self.drop_connection();
        // A datagram wakes the thread that answers them.
        if let Ok(socket) = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)) {
            let _ = socket.send_to(&[], self.queried);
        }
        if let Some(answers) = self.answers.take() {
            let _ = answers.join();
        }
    }
}

fn answer_queries(socket: &UdpSocket, server: &Server, pretend: &Pretend, stop: &Stop) {
    let mut buffer = [0; 2048];
    while let Ok((read, from)) = socket.recv_from(&mut buffer) {
        if stop.stopped() {
            return;
        }
        let query = sood::Message::parse(&buffer[..read]);
        if query.is_some_and(|query| query.asks_for_servers()) {
            pretend.lock().queries += 1;
            let _ = socket.send_to(&sood::Message::reply(server).bytes(), from);
        }
    }
}

/// Serve one connection till it ends.
fn serve(pretend: &Pretend, taken: &Taken) {
    let Ok(mut poller) = Poller::new(&Clock::system()) else {
        return;
    };
    let accepted = (taken.stream.try_clone()).and_then(|stream| Channel::accept(stream, &poller));
    let Ok(mut channel) = accepted else {
        return;
    };
    let (says, said) = poller.orders();
    let number = {
        let mut state = pretend.lock();
        state.accepted += 1;
        let number = state.accepted;
        state.connection = Some(Outgoing { number, says });
        number
    };
    let _ = talk(pretend, &mut channel, &said, &mut poller);
    drop(channel);
    let mut state = pretend.lock();
    state.ended += 1;
    if (state.connection.as_ref()).is_none_or(|now| now.number == number) {
        state.connection = None;
        state.register = None;
        state.subscribed = None;
        state.sessions.clear();
        state.playing = None;
        state.next = None;
    }
}

/// Send what's `said` over `channel`, and answer what comes, till either
/// end closes it.
fn talk(
    pretend: &Pretend,
    channel: &mut Channel,
    said: &mpsc::Receiver<Say>,
    poller: &mut Poller,
) -> io::Result<()> {
    let mut closes = false;
    loop {
        while let Ok(say) = said.try_recv() {
            match say {
                Say::Message(message) => channel.send(&message),
                Say::Ping => channel.write(websocket::Outgoing::Ping(b"there?")),
                Say::Close => closes = true,
            }
        }
        let now = poller.clock().now();
        if closes {
            if channel.flush(now)? {
                return Ok(());
            }
        } else {
            match channel.next(now)? {
                Came::Message(message) => {
                    hear(pretend, message);
                    continue;
                }
                Came::Closed => return Ok(()),
                Came::Nothing => {}
            }
        }
        poller.wait(channel.deadline())?;
    }
}

fn hear(pretend: &Pretend, message: Message) {
    let mut state = pretend.lock();
    let name = message.name.rsplit('/').next().unwrap_or_default();
    let asked = Asked {
        name: name.to_owned(),
        body: message.body,
    };
    state.asked.push(asked.clone());
    if message.verb != Verb::Request {
        return;
    }
    if state.manners == Manners::Silent {
        state.unanswered.push((message.id, asked));
    } else {
        state.answer(message.id, &asked);
    }
}

#[cfg(test)]
#[path = "tests/fake.rs"]
mod tests;
