//! A renderer for tests, which runs in the same process.
//!
//! It is a [`Receiver`] that answers searches at its own address. A test can
//! look at its state, and can change it like a user with a remote control.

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

/// The address that the renderer reports after
/// [`FakeRenderer::play_something_else`].
pub const SOMETHING_ELSE: &str = "http://192.0.2.99/something-else.mp4";

/// The kind of renderer to imitate.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A TV, which sends events for its playback and its volume.
    Tv,
    /// A speaker without events. It supports seeks only by absolute time.
    Speaker,
}

/// A subscription to the events of a service.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Subscriber {
    /// The type of the service.
    pub service: String,
    /// The id of the subscription.
    pub sid: String,
    /// The address that receives the events.
    pub callback: String,
    /// The number of times that the subscription was renewed.
    pub renewals: u32,
}

/// The state of the renderer, and the requests that it received.
///
/// A test can set many of these fields to make the renderer behave like a
/// difficult device.
#[derive(Debug)]
pub struct State {
    /// The actions that the renderer received, in order.
    pub calls: Vec<Call>,
    /// The address of the current media.
    pub uri: String,
    /// The address of the track that the renderer reports, if it is not the
    /// same as `uri`.
    pub track: Option<String>,
    /// The metadata of the current media, in DIDL-Lite format.
    pub metadata: String,
    /// The address and the metadata of the next media.
    pub next: Option<(String, String)>,
    /// The transport state, as the renderer reports it.
    pub transport: String,
    /// The position in seconds.
    pub position: f64,
    /// The duration in seconds.
    pub duration: f64,
    /// The volume, from 0 to 100.
    pub volume: u32,
    /// Whether the renderer is muted.
    pub muted: bool,
    /// The active subscriptions.
    pub subscribers: Vec<Subscriber>,
    /// The ids of the subscriptions that were cancelled.
    pub unsubscribed: Vec<String>,
    /// The names of the actions that the renderer refuses, with the UPnP error
    /// code of each.
    pub refuse: Vec<(String, u16)>,
    /// Whether the renderer supports seeks by relative time (`REL_TIME`). If
    /// it is `false`, it supports only absolute time (`ABS_TIME`).
    pub rel_time: bool,
    /// Whether the renderer refuses new media during playback.
    pub locked_while_playing: bool,
    /// An action and a position. After the renderer answers this action, it
    /// plays from this position. This imitates a renderer that starts between
    /// two status requests.
    pub plays_after: Option<(String, f64)>,
    /// Whether the renderer delays its answers. It still carries out the
    /// actions, and accepts new ones. The answers are sent when this becomes
    /// `false`.
    pub answers_held: bool,
    /// The name of an action from which the renderer delays its answers.
    /// Earlier actions are answered normally.
    pub held_from: Option<String>,
    /// The number of answers that are delayed now.
    pub answers_waiting: usize,
    /// Whether the renderer delays its answers to renewed subscriptions. The
    /// answers are sent when this becomes `false`.
    pub renewals_held: bool,
    /// Whether the events of the renderer get lost, for example because of a
    /// firewall.
    pub silent: bool,
    /// The duration of a subscription, in seconds.
    pub subscription: u64,
    /// The time until an announcement expires, in seconds.
    pub max_age: u64,
    /// Whether the renderer answers searches.
    pub answers: bool,
    /// The number of searches that the renderer received.
    pub searches: u32,
    /// The list of supported formats, as protocol info. The initial value
    /// comes from a Samsung TV or a Sonos speaker.
    pub sink: String,
}

impl State {
    /// Returns the calls of this `action`.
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

    /// Why it refuses the action it was asked for last, if it does.
    fn refused(&self) -> Option<Fault> {
        let call = self.calls.last()?;
        let (_, code) = self.refuse.iter().find(|it| it.0 == call.action)?;
        Some(Fault::from_code(&call.service, *code))
    }

    /// Do what it's told, or say why not.
    fn do_as(&mut self, told: Told) -> Result<(), Fault> {
        if let Some(refused) = self.refused() {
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

    fn refuses(&self, _action: &str) -> Option<Fault> {
        self.0.lock().refused()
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

/// A renderer for tests.
///
/// The renderer stops when this value is dropped.
pub struct FakeRenderer {
    kind: Kind,
    receiver: Receiver,
    /// Found, till it goes away.
    announced: Option<Announced>,
    searched_at: SocketAddr,
    pretend: Arc<Pretend>,
}

impl FakeRenderer {
    /// Starts a renderer on the loopback interface.
    ///
    /// # Panics
    ///
    /// Panics if the renderer cannot start.
    pub fn start(kind: Kind) -> Self {
        Self::start_at(kind, (Ipv4Addr::LOCALHOST, 0).into())
    }

    /// Starts a renderer at the address `at`, and lets the system choose the
    /// ports.
    ///
    /// # Panics
    ///
    /// Panics if the renderer cannot start.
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

    /// Returns the kind of renderer.
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Returns the address of the device description.
    pub fn location(&self) -> String {
        format!("http://{}/description.xml", self.receiver.address())
    }

    /// Returns the renderer as a [`Browser`](crate::Browser) finds it.
    ///
    /// # Panics
    ///
    /// Panics if the device description cannot be read.
    pub fn device(&self) -> Device {
        Device::describe(&self.location()).unwrap()
    }

    /// Returns the address where the renderer answers searches.
    pub fn search_at(&self) -> SocketAddr {
        self.searched_at
    }

    /// Locks the state and returns it.
    ///
    /// When the lock is released, each thread that waits in
    /// [`wait_for`](Self::wait_for) looks at the state again.
    pub fn state(&self) -> Changing<'_, State> {
        self.pretend.0.lock()
    }

    /// Waits until `ready` returns `true` for the state.
    ///
    /// There is no time limit. The result is always `true`, so a test can pass
    /// it to `assert!`.
    pub fn wait_for(&self, ready: impl Fn(&State) -> bool) -> bool {
        drop(self.pretend.0.wait_until(ready));
        true
    }

    /// Sends an announcement to the address `to`.
    pub fn announce(&self, to: SocketAddr) {
        self.tell(true, to);
    }

    /// Sends a goodbye message to the address `to`.
    pub fn byebye(&self, to: SocketAddr) {
        self.tell(false, to);
    }

    fn tell(&self, here: bool, to: SocketAddr) {
        let announced = self.announced.as_ref().expect("it's not gone away");
        announced.tell(here, to).unwrap();
    }

    /// Plays the current media to its end. The subscribers know about it when
    /// this function returns.
    pub fn finish(&self) {
        self.receiver.change_and_tell(|| {
            let mut state = self.state();
            state.transport = "STOPPED".into();
            state.position = state.duration;
        });
    }

    /// Ends the current media and starts the next one.
    ///
    /// # Panics
    ///
    /// Panics if there is no next media.
    pub fn go_on(&self) {
        self.receiver.change_and_tell(|| {
            let mut state = self.state();
            let (url, metadata) = state.next.take().expect("something to go on to");
            state.set(url, metadata);
        });
    }

    /// Plays the current media again from the start, as a user with a remote
    /// control does.
    pub fn play_again(&self) {
        self.receiver.change_and_tell(|| {
            let mut state = self.state();
            state.transport = "PLAYING".into();
            state.position = 0.0;
        });
    }

    /// Plays [`SOMETHING_ELSE`], as if another program started it.
    pub fn play_something_else(&self) {
        self.receiver.change_and_tell(|| {
            let mut state = self.state();
            state.uri = SOMETHING_ELSE.into();
            state.transport = "PLAYING".into();
            state.position = 0.0;
        });
    }

    /// Changes the volume, as a user with a remote control does.
    pub fn turn_volume(&self, volume: u32) {
        (self.receiver).change_and_tell(|| self.state().volume = volume);
    }

    /// Removes all subscriptions, as a restart does.
    pub fn forget_subscribers(&self) {
        self.receiver.forget_subscriptions();
    }

    /// Stops all answers, as if the renderer was switched off.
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
