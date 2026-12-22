//! A pretend renderer on this computer, for tests here and in what uses the
//! crate: a [`Receiver`] found by a search sent straight to it, whose state
//! can be looked at, and changed as from its remote.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use network::clock::Clock;
use network::sync::{Changing, Watched};

use crate::announce::Announced;
use crate::device::Device;
use crate::media::{Described, TransportState};
pub use crate::receiver::Call;
use crate::receiver::{Answering, Config, Heard, Owner, Playback, Receiver, SeekBy, Told};
use crate::soap::Fault;

/// What it says it plays something else when told to.
pub const SOMETHING_ELSE: &str = "http://192.0.2.99/something-else.mp4";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A TV, with events for its transport and its volume.
    Tv,
    /// A speaker without events, to be asked, that seeks only by absolute
    /// time.
    Speaker,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Subscriber {
    /// The service's type.
    pub service: String,
    pub sid: String,
    pub callback: String,
    pub renewals: u32,
}

#[derive(Debug)]
pub struct State {
    pub calls: Vec<Call>,
    /// What it was given to play, and the DIDL-Lite with it.
    pub uri: String,
    /// The track it says it plays, when that isn't `uri`.
    pub track: Option<String>,
    pub metadata: String,
    /// What it was given to play next, and the DIDL-Lite with it.
    pub next: Option<(String, String)>,
    /// AVTransport's state, as it says it.
    pub transport: String,
    /// Seconds.
    pub position: f64,
    pub duration: f64,
    /// 0 to 100.
    pub volume: u32,
    pub muted: bool,
    pub subscribers: Vec<Subscriber>,
    /// The SIDs unsubscribed.
    pub unsubscribed: Vec<String>,
    /// What it refuses to be told, by the action, with UPnP's number.
    pub refuse: Vec<(String, u16)>,
    /// Whether it seeks by REL_TIME, or only ABS_TIME.
    pub rel_time: bool,
    /// Whether it refuses another URI while it plays.
    pub locked_while_playing: bool,
    /// Once it has answered the action, it plays from the position, as
    /// one that starts somewhere between two questions.
    pub plays_after: Option<(String, f64)>,
    /// Whether it holds its answers to actions, once it's taken and done
    /// them, till this is let go of. It takes what's asked meanwhile.
    pub answers_held: bool,
    /// The action it holds its answers from on, once it's asked that:
    /// what it's asked before is answered.
    pub held_from: Option<String>,
    /// How many answers it holds now.
    pub answers_waiting: usize,
    /// Whether it holds its answers to renewals, once it's counted them,
    /// till this is let go of.
    pub renewals_held: bool,
    /// Whether the events it's subscribed to never come, as when a
    /// firewall stops them.
    pub silent: bool,
    /// How long a subscription lasts, in seconds.
    pub subscription: u64,
    /// The max-age its adverts and answers give, in seconds.
    pub max_age: u64,
    /// Whether it answers searches.
    pub answers: bool,
    pub searches: u32,
    /// What it says it plays: ConnectionManager's sink protocol info, a
    /// Samsung TV's or a Sonos speaker's to start with.
    pub sink: String,
}

impl State {
    /// The calls of `action`.
    pub fn received(&self, action: &str) -> Vec<&Call> {
        self.calls
            .iter()
            .filter(|call| call.action == action)
            .collect()
    }

    /// The body of an event telling `service`'s state.
    #[cfg(test)]
    pub(crate) fn last_change(&self, service: crate::services::Offered) -> String {
        crate::receiver::last_change(service, &self.playback())
    }

    fn playback(&self) -> Playback {
        let (next_url, next_metadata) = self.next.clone().unwrap_or_default();
        Playback {
            next_url,
            next_metadata,
            url: self.uri.clone(),
            metadata: self.metadata.clone(),
            track: self.track.clone(),
            state: TransportState::parse(&self.transport),
            failed: false,
            position: self.position,
            duration: self.duration,
            volume: self.volume,
            muted: self.muted,
        }
    }

    /// Be at the start of what's at `url`.
    fn set(&mut self, url: String, metadata: String) {
        self.uri = url;
        self.duration = Described::read(&metadata).duration.unwrap_or(0.0);
        self.metadata = metadata;
        self.position = 0.0;
    }

    /// Do what it's told, or say why not.
    fn do_as(&mut self, told: Told) -> Result<(), Fault> {
        let asked = self.calls.last();
        let refused = asked.and_then(|call| {
            let (_, code) = self.refuse.iter().find(|it| it.0 == call.action)?;
            Some(Fault::from_code(&call.service, *code))
        });
        if let Some(refused) = refused {
            return Err(refused);
        }
        match told {
            Told::Set { .. } if self.locked_while_playing && self.transport == "PLAYING" => {
                return Err(Fault::TransportLocked);
            }
            Told::Set { url, metadata } => {
                self.set(url, metadata);
                self.transport = "STOPPED".into();
            }
            Told::Next { url, metadata } => {
                self.next = (!url.is_empty()).then_some((url, metadata));
            }
            Told::Play if self.uri.is_empty() => return Err(Fault::TransitionNotAvailable),
            Told::Play => self.transport = "PLAYING".into(),
            Told::Pause if self.transport != "PLAYING" => {
                return Err(Fault::TransitionNotAvailable);
            }
            Told::Pause => self.transport = "PAUSED_PLAYBACK".into(),
            Told::Stop => {
                self.transport = "STOPPED".into();
                self.position = 0.0;
            }
            Told::Seek { by, .. } if by == SeekBy::Track && !self.rel_time => {
                return Err(Fault::SeekModeNotSupported);
            }
            Told::Seek { to, .. } => self.position = to,
            Told::Volume(volume) => self.volume = volume,
            Told::Muted(muted) => self.muted = muted,
        }
        Ok(())
    }
}

/// Its state, as the receiver's owner.
struct Pretend(Watched<State>);

impl Owner for Pretend {
    fn told(&self, told: Told) -> Result<(), Fault> {
        self.0.lock().do_as(told)
    }

    fn playback(&self) -> Playback {
        self.0.lock().playback()
    }

    fn sink(&self) -> String {
        self.0.lock().sink.clone()
    }

    fn heard(&self, heard: Heard) {
        let mut state = self.0.lock();
        match heard {
            Heard::Asked(call) => state.calls.push(call),
            Heard::Subscribed {
                sid,
                service,
                callback,
                ..
            } => state.subscribers.push(Subscriber {
                service,
                sid,
                callback,
                renewals: 0,
            }),
            Heard::Renewed { sid } => {
                for subscriber in &mut state.subscribers {
                    if subscriber.sid == sid {
                        subscriber.renewals += 1;
                    }
                }
            }
            Heard::Gone { sid, unsubscribed } => {
                state.subscribers.retain(|subscriber| subscriber.sid != sid);
                if unsubscribed {
                    state.unsubscribed.push(sid);
                }
            }
        }
    }

    fn deliver(&self, answering: Answering<'_>) {
        match answering {
            Answering::Action(call) => {
                let mut state = self.0.lock();
                let after = state
                    .plays_after
                    .take_if(|(after, _)| *after == call.action);
                if let Some((_, position)) = after {
                    state.transport = "PLAYING".into();
                    state.position = position;
                }
                if state
                    .held_from
                    .take_if(|from| *from == call.action)
                    .is_some()
                {
                    state.answers_held = true;
                }
                if !state.answers_held {
                    return;
                }
                state.answers_waiting += 1;
                drop(state);
                self.0
                    .wait_until(|state| !state.answers_held)
                    .answers_waiting -= 1;
            }
            Answering::Subscription { renewed: true } => {
                drop(self.0.wait_until(|state| !state.renewals_held));
            }
            Answering::Subscription { renewed: false } => {}
        }
    }

    fn subscription(&self) -> Duration {
        Duration::from_secs(self.0.lock().subscription)
    }

    fn events_arrive(&self) -> bool {
        !self.0.lock().silent
    }

    fn answers_search(&self) -> bool {
        let mut state = self.0.lock();
        if state.answers {
            state.searches += 1;
        }
        state.answers
    }

    fn max_age(&self) -> Duration {
        Duration::from_secs(self.0.lock().max_age)
    }
}

pub struct FakeRenderer {
    kind: Kind,
    receiver: Receiver,
    /// Found, till it goes away.
    announced: Option<Announced>,
    searched_at: SocketAddr,
    pretend: Arc<Pretend>,
}

impl FakeRenderer {
    pub fn start(kind: Kind) -> Self {
        Self::start_at(kind, (Ipv4Addr::LOCALHOST, 0).into())
    }

    /// One at `at`'s address, in its zone, on ports of its own.
    pub fn start_at(kind: Kind, mut at: SocketAddr) -> Self {
        static STARTED: AtomicU64 = AtomicU64::new(1);
        at.set_port(0);
        let (name, model, sink) = match kind {
            Kind::Tv => (
                "[TV] Fake",
                "Fake TV",
                include_str!("../fixtures/samsung-protocol-info.txt"),
            ),
            Kind::Speaker => (
                "Fake Speaker",
                "Fake Speaker",
                include_str!("../fixtures/sonos-protocol-info.txt"),
            ),
        };
        let pretend = Arc::new(Pretend(Watched::new(State {
            calls: Vec::new(),
            uri: String::new(),
            track: None,
            metadata: String::new(),
            next: None,
            transport: "NO_MEDIA_PRESENT".into(),
            position: 0.0,
            duration: 0.0,
            volume: 20,
            muted: false,
            subscribers: Vec::new(),
            unsubscribed: Vec::new(),
            refuse: Vec::new(),
            rel_time: kind == Kind::Tv,
            locked_while_playing: false,
            plays_after: None,
            answers_held: false,
            held_from: None,
            answers_waiting: 0,
            renewals_held: false,
            silent: false,
            subscription: 300,
            max_age: 1800,
            answers: true,
            searches: 0,
            sink: sink.to_owned(),
        })));
        let number = STARTED.fetch_add(1, Ordering::Relaxed);
        let config = Config {
            udn: format!("uuid:00000000-0000-1000-8000-{number:012x}"),
            name: name.into(),
            manufacturer: "Plays".into(),
            model: model.into(),
            evented: kind == Kind::Tv,
            address: at,
            clock: Clock::system(),
        };
        let receiver = Receiver::start(config, Arc::clone(&pretend) as Arc<dyn Owner>).unwrap();
        let announced = Announced::apart(&receiver.shared).unwrap();
        Self {
            kind,
            searched_at: announced.searched_at().unwrap(),
            receiver,
            announced: Some(announced),
            pretend,
        }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Where its description is, as it's reached: in its zone where it's
    /// link-local.
    pub fn location(&self) -> String {
        format!("http://{}/description.xml", self.receiver.address())
    }

    /// As it's found.
    pub fn device(&self) -> Device {
        Device::describe(&self.location()).unwrap()
    }

    /// Where it answers searches.
    pub fn search_at(&self) -> SocketAddr {
        self.searched_at
    }

    /// Its state, locked: what waits for it to change looks again once
    /// it's let go of.
    pub fn state(&self) -> Changing<'_, State> {
        self.pretend.0.lock()
    }

    /// Wait for `ready` to hold, however long that takes: true once it
    /// does.
    pub fn wait_for(&self, ready: impl Fn(&State) -> bool) -> bool {
        drop(self.pretend.0.wait_until(ready));
        true
    }

    /// Say it's here, to `to`, as it would to SSDP's group.
    pub fn announce(&self, to: SocketAddr) {
        self.tell(true, to);
    }

    /// Say it's going, to `to`.
    pub fn byebye(&self, to: SocketAddr) {
        self.tell(false, to);
    }

    fn tell(&self, here: bool, to: SocketAddr) {
        let announced = self.announced.as_ref().expect("it's not gone away");
        announced.tell(here, to).unwrap();
    }

    /// Play to the end, those subscribed told once this returns, as of what
    /// else it does on its own.
    pub fn finish(&self) {
        {
            let mut state = self.state();
            state.transport = "STOPPED".into();
            state.position = state.duration;
        }
        self.receiver.changed_and_told();
    }

    /// Go on to what it was given to play next, by itself, as what it
    /// plays ends.
    pub fn go_on(&self) {
        {
            let mut state = self.state();
            let (url, metadata) = state.next.take().expect("something to go on to");
            state.set(url, metadata);
        }
        self.receiver.changed_and_told();
    }

    /// Play what it was given again from the start, as from its remote.
    pub fn play_again(&self) {
        {
            let mut state = self.state();
            state.transport = "PLAYING".into();
            state.position = 0.0;
        }
        self.receiver.changed_and_told();
    }

    /// Play something else, as from another controller.
    pub fn play_something_else(&self) {
        {
            let mut state = self.state();
            state.uri = SOMETHING_ELSE.into();
            state.transport = "PLAYING".into();
            state.position = 0.0;
        }
        self.receiver.changed_and_told();
    }

    /// Turn its volume, as from its remote.
    pub fn turn_volume(&self, volume: u32) {
        self.state().volume = volume;
        self.receiver.changed_and_told();
    }

    /// Forget who subscribed, as when it's restarted.
    pub fn forget_subscribers(&self) {
        self.receiver.forget_subscriptions();
    }

    /// Stop answering anything, as when it's switched off.
    pub fn go_away(&mut self) {
        // What's held is answered.
        {
            let mut state = self.state();
            state.renewals_held = false;
            state.answers_held = false;
            state.held_from = None;
        }
        self.announced = None;
        self.receiver.stop();
    }
}

impl Drop for FakeRenderer {
    fn drop(&mut self) {
        self.go_away();
    }
}

#[cfg(test)]
#[path = "tests/fake.rs"]
mod tests;
