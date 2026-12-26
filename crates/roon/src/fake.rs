//! A pretend Roon Server on this computer, for tests: it answers queries,
//! has the zones it's given, and plays nothing, but keeps what it was
//! asked, and ends a track the ways a server does.

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::{self, JoinHandle};

use network::clock::Clock;
use network::listening::{Connections, Limits, Listening, Taken};
use network::sync::{Changing, Stop, Watched};
use serde_json::{Value, json};

use crate::channel::{Channel, Reading};
use crate::moo::{Message, Verb};
use crate::sood::{self, Server};
use crate::websocket::Outgoing;

/// The token it gives.
pub const TOKEN: &str = "fake-token";
/// The zone it has at first, and that zone's output.
pub const ZONE: &str = "fake-zone";
pub const OUTPUT: &str = "fake-output";

/// A request it was sent.
#[derive(Clone, PartialEq, Debug)]
pub struct Asked {
    /// Without its service: `play`.
    pub name: String,
    pub body: Value,
}

/// A track it was given.
#[derive(Clone, PartialEq, Debug)]
pub struct Given {
    /// The request that gave it, which what it does is said to.
    request: u64,
    pub url: String,
    /// What was asked of it.
    pub body: Value,
}

/// Whether it answers what it's asked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Manners {
    Answers,
    /// It says nothing, as one that has hung.
    Silent,
    /// It refuses all it's asked.
    Refuses,
}

/// What it was asked, and is doing.
pub struct State {
    pub asked: Vec<Asked>,
    /// Whether the user has enabled the extension.
    pub enabled: bool,
    pub manners: Manners,
    /// The zones, as it says them.
    pub zones: Vec<Value>,
    /// What it plays, and what it's to play next.
    pub playing: Option<Given>,
    pub next: Option<Given>,
    /// What it was asked while silent, by the requests' ids.
    unanswered: Vec<(u64, Asked)>,
    /// How long it says a song is, in milliseconds.
    pub length: u64,
    /// How many times it was searched for.
    pub queries: usize,
    /// How many connections it had have ended.
    pub ended: usize,
    channel: Option<Arc<Channel>>,
    /// The requests answered as things change.
    register: Option<u64>,
    subscribed: Option<u64>,
    session: Option<u64>,
}

impl State {
    /// What it was asked by the name of `name`.
    pub fn asked(&self, name: &str) -> Vec<&Value> {
        self.asked
            .iter()
            .filter(|asked| asked.name == name)
            .map(|asked| &asked.body)
            .collect()
    }

    fn send(&self, message: &Message) {
        if let Some(channel) = &self.channel {
            let _ = channel.send(message);
        }
    }

    fn say(&self, id: u64, name: &str, body: Value) {
        self.send(&Message::new(Verb::Continue, name, id, body));
    }

    fn finish(&self, id: u64, name: &str) {
        self.send(&Message::complete(id, name, Value::Null));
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

    fn end_session(&mut self) {
        if let Some(playing) = self.playing.take() {
            self.finish(playing.request, "StoppedUser");
        }
        if let Some(next) = self.next.take() {
            self.finish(next.request, "Cleared");
        }
        if let Some(session) = self.session.take() {
            self.finish(session, "SessionEnded");
        }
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
                self.session = Some(id);
                self.say(id, "SessionBegan", json!({"session_id": "fake-session"}));
            }
            "end_session" => {
                self.end_session();
                self.finish(id, "SessionEnded");
            }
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

pub struct FakeServer {
    server: Server,
    state: Arc<Pretend>,
    /// None once it's gone.
    listening: Option<Listening>,
    answers: Option<JoinHandle<()>>,
    queried: SocketAddr,
    stop: Arc<Stop>,
}

/// A zone as the server says it: `id`, called `name`, its one output,
/// `output`, at `volume` of 100, no louder than 50.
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
    /// One whose user hasn't enabled the extension, with one zone.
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
            channel: None,
            register: None,
            subscribed: None,
            session: None,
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

    /// One whose user has enabled the extension.
    pub fn enabled() -> Self {
        let fake = Self::start();
        fake.state().enabled = true;
        fake
    }

    /// The server as a browser finds it.
    pub fn server(&self) -> Server {
        self.server.clone()
    }

    /// Where it answers queries.
    pub fn queried_at(&self) -> SocketAddr {
        self.queried
    }

    /// Its state, locked: those waiting on it look at it again once it's
    /// let go of.
    pub fn state(&self) -> Changing<'_, State> {
        self.state.lock()
    }

    /// Wait for `done` to be true of its state, however long that takes:
    /// true once it is, for a test to assert.
    pub fn wait_for(&self, done: impl Fn(&State) -> bool) -> bool {
        drop(self.state.wait_until(done));
        true
    }

    /// The user enables the extension.
    pub fn enable(&self) {
        let mut state = self.state();
        state.enabled = true;
        state.let_in();
    }

    /// Go on, once it was silent, with what it was asked meanwhile.
    pub fn answer_at_last(&self) {
        let mut state = self.state();
        state.manners = Manners::Answers;
        for (id, asked) in std::mem::take(&mut state.unanswered) {
            state.answer(id, &asked);
        }
    }

    /// What it was given plays.
    pub fn plays(&self) {
        self.say("Playing");
    }

    /// It's this far into what it plays, in seconds.
    pub fn is_at(&self, seconds: u64) {
        let state = self.state();
        if let Some(playing) = &state.playing {
            let body = json!({"seek_position_ms": seconds * 1000});
            state.say(playing.request, "Time", body);
        }
    }

    /// Say `name` of what it plays, which goes on.
    pub fn say(&self, name: &str) {
        let state = self.state();
        if let Some(playing) = &state.playing {
            state.say_of(playing, name);
        }
    }

    /// What it plays is over, as `name` says.
    pub fn finish(&self, name: &str) {
        let mut state = self.state();
        if let Some(playing) = state.playing.take() {
            state.finish(playing.request, name);
        }
    }

    /// What it plays comes to its end, and it goes on to what it was given
    /// to play next.
    pub fn go_on(&self) {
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

    /// What it plays comes to its end, and what it was given to play next
    /// with it, unplayed: as where that's of another rate or depth.
    pub fn go_no_further(&self) {
        let mut state = self.state();
        let over = [state.playing.take(), state.next.take()];
        for given in over.into_iter().flatten() {
            state.finish(given.request, "EndedNaturally");
        }
    }

    /// The session is over there, as `name` says.
    pub fn finish_session(&self, name: &str) {
        let mut state = self.state();
        if let Some(session) = state.session.take() {
            state.finish(session, name);
        }
    }

    /// Its zones are these from now on, those before gone.
    pub fn set_zones(&self, zones: Vec<Value>) {
        let mut state = self.state();
        let before = std::mem::replace(&mut state.zones, zones);
        if let Some(id) = state.subscribed {
            let gone: Vec<&Value> = before.iter().map(|zone| &zone["zone_id"]).collect();
            let body = json!({"zones_removed": gone, "zones_added": state.zones});
            state.say(id, "Changed", body);
        }
    }

    /// Ask the extension for `name`, as the server does.
    pub fn ask(&self, name: &str) {
        let state = self.state();
        state.send(&Message::request(7, name, Value::Null));
    }

    /// Ping it as a WebSocket is.
    pub fn ping(&self) {
        if let Some(channel) = &self.state().channel {
            let _ = channel.write(Outgoing::Ping(b"there?"));
        }
    }

    /// Go off the network: its connection closed, and no more taken.
    pub fn go_away(&mut self) {
        self.listening = None;
    }

    /// Close the connection, as a server that restarts does.
    pub fn drop_connection(&self) {
        let channel = self.state().channel.take();
        if let Some(channel) = channel {
            channel.close();
        }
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
    let accepted = taken.stream.try_clone().and_then(Channel::accept);
    let Ok((channel, mut reading)) = accepted else {
        return;
    };
    pretend.lock().channel = Some(Arc::clone(&channel));
    hear(pretend, &mut reading);
    let mut state = pretend.lock();
    state.ended += 1;
    let is_it = (state.channel.as_ref()).is_none_or(|now| Arc::ptr_eq(now, &channel));
    if is_it {
        state.channel = None;
        state.register = None;
        state.subscribed = None;
        state.session = None;
        state.playing = None;
        state.next = None;
    }
}

fn hear(pretend: &Pretend, reading: &mut Reading) {
    while let Ok(Some(message)) = reading.next() {
        let mut state = pretend.lock();
        let name = message.name.rsplit('/').next().unwrap_or_default();
        let asked = Asked {
            name: name.to_owned(),
            body: message.body,
        };
        state.asked.push(asked.clone());
        if message.verb != Verb::Request {
            continue;
        }
        if state.manners == Manners::Silent {
            state.unanswered.push((message.id, asked));
        } else {
            state.answer(message.id, &asked);
        }
    }
}

#[cfg(test)]
#[path = "tests/fake.rs"]
mod tests;
