//! The audio engine: the outputs that players play through, and the device of
//! each output.
//!
//! The output of the app plays through the device that is picked in Settings →
//! Audio, or through the default device of the system. A block can have a
//! device of its own. A window on a TV can play through the speakers of the
//! TV. All blocks that play through the same device share one output.
//!
//! If a picked device is not connected, the settings decide what happens.
//! Either the sound waits for the device while the players continue in
//! silence, or it goes through the default device of the system. In both
//! cases, the sound returns to the picked device when it is connected again.
//!
//! Opening a device can take a while, so each output opens its devices on its
//! own thread.
//!
//! AirPlay speakers are outputs too (`speakers`). If a speaker asks for a PIN,
//! a window asks the user for it, and the sound starts after the pairing.
//! Bluetooth headphones and speakers that are paired but not connected are
//! also outputs (`bluetooth`). Plays connects them when the user picks them.
//!
//! The engine does not know the windows of the app. It asks them for what only
//! they can do through [`Windows`], which the app sets.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{App, AppContext as _, Global};

use super::bluetooth::{self, Paired};
use super::speaker_formats::SpeakerFormats;
use super::speakers::Speakers;

use crate::cast::AppPairings;
use crate::cast::pairing::StartPairing;
use crate::cast::target::{Asks, Error as PairingError, Pairing};
use crate::files::Folder;
use crate::hooks::Unhooked;
use crate::settings::{AudioDevice, AudioOutputSettings, Save, Settings};
use airplay::{Command, NowPlaying};
use media::clock::Time;
use media::output::{self, DeviceEvent, DeviceInfo, OpenError, Playing};
use media::{AudioOutput, Mixer};

/// How often a device that isn't connected is looked for.
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// How long until a device that is there but wouldn't play is tried again.
const RETRY_AFTER: Duration = Duration::from_secs(10);

/// Where the sound of an output goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Route {
    /// The sound plays through the device `playing`. If the default device of
    /// the system replaces a missing device, `missing` is the name of that
    /// missing device.
    Device {
        playing: Playing,
        missing: Option<String>,
    },
    /// There is no sound. The settings say to wait for the picked device,
    /// which has this name.
    Waiting(String),
    /// There is no sound, for this reason.
    Unavailable(String),
    /// There is no sound yet. The device with this name is being opened.
    Opening(String),
}

/// What reaches the UI thread from audio threads, with the routing it is
/// about (`Output::generation`), as one routed since is past it.
enum Event {
    Device(u64, DeviceEvent),
    /// The device wanted is there again, or it is time to try it again.
    Back(u64),
    /// An output was connected or disconnected.
    Devices,
    /// Where an output's device thread routed it.
    Routed(u64, Routed),
    /// What an output plays through now, having followed the system's
    /// default to another device.
    FollowedTo(u64, Playing),
}

/// What an output's device thread is asked to do.
enum Request {
    /// Play through `wanted`, or as near as there is, opening devices from
    /// `devices`, as routing `generation`.
    Route {
        wanted: AudioOutputSettings,
        generation: u64,
        devices: Arc<Devices>,
    },
    /// The system's default output changed, and the stream with it, while
    /// routed as `generation`.
    FollowDefault(u64),
    /// This plays through it from now on, for an AirPlay speaker to show.
    Show(Option<NowPlaying>),
}

/// Where a device thread routed its output.
struct Routed {
    route: Route,
    /// The device to look for while it can't be played through.
    watch: Option<WatchFor>,
    /// The device wanted, which wants to be paired with the PIN it shows,
    /// or asks for its password, before it plays; and which.
    needs_pin: Option<(AudioDevice, Asks)>,
}

/// A device that couldn't be played through: `id`, or with `None` the
/// system's default, and whether it wasn't there at all.
struct WatchFor {
    id: Option<String>,
    missing: bool,
}

/// An output, and where its sound goes.
struct Output {
    /// What its players play into.
    mixer: Arc<Mixer>,
    /// What plays through it, for an AirPlay speaker it plays through to
    /// show, as its thread was told. It's no news to those who watch the
    /// engine: some of them say what plays each time they hear of any.
    now: RefCell<Option<NowPlaying>>,
    /// Asks the thread that holds its `AudioOutput`, and opens its devices,
    /// to route it.
    device: Sender<Request>,
    route: Route,
    /// What it was asked for when it was routed.
    wanted: AudioOutputSettings,
    /// Its routing, numbered among all of the engine's, which events about
    /// it name.
    generation: u64,
    /// Looks for the device wanted while it can't be played through.
    watch: Option<Watch>,
}

/// Holds an output's `AudioOutput`, which can't leave the thread that
/// made it, and opens its devices as asked: that can take longer than the
/// UI thread can wait. Says through `events` where it routed it, and ends,
/// the output with it, once nothing can ask it anything.
fn device_thread(mixer: Arc<Mixer>, requests: Receiver<Request>, events: UnboundedSender<Event>) {
    let mut output = AudioOutput::with_mixer(mixer);
    while let Ok(first) = requests.recv() {
        let asked: Vec<Request> = std::iter::once(first).chain(requests.try_iter()).collect();
        // A routing asked for since makes those asked before it moot, but
        // not what to show, which a speaker it opens shows at once.
        let last = (asked.iter())
            .rposition(|request| matches!(request, Request::Route { .. }))
            .unwrap_or_default();
        let still = |(at, request): (usize, Request)| {
            (at >= last || matches!(request, Request::Show(_))).then_some(request)
        };
        for request in asked.into_iter().enumerate().filter_map(still) {
            let event = match request {
                Request::Route {
                    wanted,
                    generation,
                    devices,
                } => Event::Routed(
                    generation,
                    route(&mut output, &wanted, generation, &devices, &events),
                ),
                Request::FollowDefault(generation) => {
                    output.followed_default();
                    let Some(playing) = output.playing() else {
                        continue;
                    };
                    Event::FollowedTo(generation, playing.clone())
                }
                Request::Show(now) => {
                    output.show(now);
                    continue;
                }
            };
            if events.unbounded_send(event).is_err() {
                return;
            }
        }
    }
}

/// Play `output` through `wanted`, or as near as there is, opening devices
/// from `devices`, as routing `generation`, which events about it name.
fn route(
    output: &mut AudioOutput,
    wanted: &AudioOutputSettings,
    generation: u64,
    devices: &Devices,
    events: &UnboundedSender<Event>,
) -> Routed {
    let on_event = || -> OnEvent {
        let events = events.clone();
        Box::new(move |event| {
            let _ = events.unbounded_send(Event::Device(generation, event));
        })
    };
    let picked = wanted.device.as_ref();
    match (
        devices.open(output, picked.map(|d| d.id.as_str()), on_event()),
        picked,
    ) {
        (Ok(playing), _) => Routed {
            route: Route::Device {
                playing,
                missing: None,
            },
            watch: None,
            needs_pin: None,
        },
        (Err(err), Some(device)) => {
            log::info!("audio output {}: {err}", device.name);
            let missing = matches!(err, OpenError::Missing);
            let asks = match err {
                OpenError::NeedsPin => Some(Asks::Pin),
                OpenError::NeedsPassword => Some(Asks::Password),
                _ => None,
            };
            let needs_pin = asks.is_some();
            // Trying one that is there but wouldn't play again would break
            // the sound standing in for it each time: only while nothing
            // is heard. One that wants its PIN is tried again once paired.
            let watch = (missing || (wanted.wait_for_device && !needs_pin)).then(|| WatchFor {
                id: Some(device.id.clone()),
                missing,
            });
            let route = if wanted.wait_for_device {
                // Not on through what it played through before, as one
                // held for a cast would be.
                output.play_nowhere();
                Route::Waiting(device.name.clone())
            } else {
                match devices.open(output, None, on_event()) {
                    Ok(playing) => Route::Device {
                        playing,
                        missing: Some(device.name.clone()),
                    },
                    Err(err) => Route::Unavailable(unavailable(&err)),
                }
            };
            Routed {
                route,
                watch,
                needs_pin: asks.map(|asks| (device.clone(), asks)),
            }
        }
        (Err(err), None) => {
            log::warn!("no audio output: {err}");
            Routed {
                route: Route::Unavailable(unavailable(&err)),
                watch: Some(WatchFor {
                    id: None,
                    missing: matches!(err, OpenError::Missing),
                }),
                needs_pin: None,
            }
        }
    }
}

/// What happens to the device an output plays through, as it happens.
type OnEvent = Box<dyn Fn(DeviceEvent) + Send>;

/// Opens device `id` (`None`: the system's default) for an output.
type Open = fn(&mut AudioOutput, Option<&str>, OnEvent) -> Result<Playing, OpenError>;

fn play_through(
    output: &mut AudioOutput,
    id: Option<&str>,
    on_event: OnEvent,
) -> Result<Playing, OpenError> {
    output.play_through(id, on_event).cloned()
}

/// This computer's outputs: the system's, through cpal, or in tests, as
/// they say.
#[derive(Clone, Copy)]
pub(crate) struct Local {
    /// Every one there now; slow.
    pub list: fn() -> Vec<DeviceInfo>,
    /// Whether one is there now (`None`: whether there is a default).
    pub is_connected: fn(Option<&str>) -> bool,
    pub open: Open,
    /// Calls back whenever one comes or goes, where the system says.
    pub watch: fn(Box<dyn Fn() + Send + Sync>),
}

impl Local {
    const SYSTEM: Self = Self {
        list: output::devices,
        is_connected: output::is_connected,
        open: play_through,
        watch: output::watch_devices,
    };
}

/// The Bluetooth devices paired with this computer: the system's, or in
/// tests, as they say.
#[derive(Clone, Copy)]
pub(crate) struct Bluetooth {
    /// Every one that plays sound; slow.
    pub paired: fn() -> Vec<Paired>,
    /// Connect the one at this address; waits for it.
    pub connect: fn(&str) -> Result<(), String>,
}

impl Bluetooth {
    const SYSTEM: Self = Self {
        paired: bluetooth::paired,
        connect: bluetooth::connect,
    };
}

/// Where outputs find and open their devices: this computer's, the
/// Bluetooth ones paired with it, and the AirPlay speakers on the network.
pub(crate) struct Devices {
    pub local: Local,
    pub bluetooth: Bluetooth,
    pub speakers: Option<Arc<Speakers>>,
}

impl Devices {
    /// The speakers, if output `id` is one of them.
    fn speakers(&self, id: Option<&str>) -> Option<&Speakers> {
        self.speakers
            .as_deref()
            .filter(|_| id.is_some_and(Speakers::owns))
    }

    /// Every one there now, and the Bluetooth ones paired that would be
    /// once connected. Slow, so not for the UI thread.
    fn list(&self) -> Vec<DeviceInfo> {
        let mut all = (self.local.list)();
        let paired = (self.bluetooth.paired)();
        all.extend(bluetooth::not_connected(&paired, &all));
        if let Some(speakers) = &self.speakers {
            all.extend(speakers.list());
        }
        all
    }

    fn is_connected(&self, id: Option<&str>) -> bool {
        match (self.speakers(id), id) {
            (Some(speakers), Some(id)) => speakers.is_there(id),
            _ => (self.local.is_connected)(id),
        }
    }

    /// Play `output` through device `id`, or the system's default with
    /// `None`. Waits on the device, so not for the UI thread.
    fn open(
        &self,
        output: &mut AudioOutput,
        id: Option<&str>,
        on_event: OnEvent,
    ) -> Result<Playing, OpenError> {
        match (self.speakers(id), id) {
            (Some(speakers), Some(id)) => speakers.open(output, id, on_event),
            _ => (self.local.open)(output, id, on_event),
        }
    }

    /// Connect device `id`, picked, if it's a Bluetooth device paired with
    /// this computer that isn't connected. Waits for it, so not for the UI
    /// thread.
    fn bring(&self, id: &str) {
        let Some(address) = bluetooth::address(id) else {
            return;
        };
        if (self.local.is_connected)(Some(id)) {
            return;
        }
        let paired = (self.bluetooth.paired)();
        let Some(device) = paired
            .iter()
            .find(|device| device.address.eq_ignore_ascii_case(address))
        else {
            return;
        };
        match (self.bluetooth.connect)(&device.address) {
            Ok(()) => log::info!("connected {}", device.name),
            Err(err) => log::warn!("can't connect {}: {err}", device.name),
        }
    }

    /// Start pairing with device `id`, which wants the PIN it shows.
    fn pair(&self, id: &str) -> Result<Box<dyn Pairing>, PairingError> {
        match self.speakers(Some(id)) {
            Some(speakers) => speakers.pair(id),
            None => Err(PairingError::Failed(format!("{id} doesn't pair"))),
        }
    }
}

/// The output of a device blocks play through instead of the app's: one
/// picked for them, or the speakers of the screen their window was sent
/// to. Its leases hold it, and it closes as the last is let go of.
struct DeviceOutput {
    device: AudioDevice,
    output: RefCell<Output>,
}

/// A share in the output of a device.
///
/// Each block that plays through its own device holds a lease. So does each
/// window that follows the speakers of a screen. The output closes when the
/// last lease is dropped.
pub struct OutputLease {
    output: Rc<DeviceOutput>,
    mixer: Arc<Mixer>,
}

impl OutputLease {
    /// Returns the device of the output.
    pub fn device(&self) -> &AudioDevice {
        &self.output.device
    }

    /// Returns the mixer that takes the sound to play through this output.
    pub fn mixer(&self) -> &Arc<Mixer> {
        &self.mixer
    }
}

/// The audio outputs that all players share. This is a global of the app.
pub struct AudioEngine {
    /// The app's: what every block without a device of its own plays
    /// through.
    main: Output,
    /// The device outputs blocks and windows play through, held by their
    /// leases: those let go of are gone.
    others: Vec<Weak<DeviceOutput>>,
    /// Counts routings, to tell what an event is about.
    generation: u64,
    /// The output devices, as last listed.
    listed: Vec<DeviceInfo>,
    /// Counts lists of the output devices started, as each takes a while
    /// and another may start meanwhile; and which one `listed` is.
    listing: u64,
    shown: u64,
    events: UnboundedSender<Event>,
    /// Where its outputs find and open devices: `None` in tests where they
    /// play nowhere, are never routed, and list none.
    devices: Option<Arc<Devices>>,
}

impl Global for AudioEngine {}

/// The requests of the audio engine to the windows of the app.
///
/// The app sets this global when it starts. Without it, the engine asks the
/// windows nothing.
#[derive(Clone)]
pub struct Windows {
    pub ask_for_pin: AskForPin,
    pub unpick: Unpick,
    pub speaker_asks: SpeakerAsks,
}

/// Asks the user for the PIN or the password of a device, and pairs with the
/// device.
///
/// The arguments are the device, what it asks for, and the function that
/// starts the pairing.
pub type AskForPin = Rc<dyn Fn(AudioDevice, Asks, StartPairing, &mut App)>;

/// Moves the blocks and windows that play through an output back to the output
/// of the app.
///
/// The argument is the id of the output that is not picked anymore.
pub type Unpick = Rc<dyn Fn(&str, &mut App)>;

/// Carries out a command that a speaker sent, such as pause.
///
/// The command comes from the buttons or the touch surface of the speaker,
/// from Siri, or from a remote control. The first argument is the device of
/// the output. `None` is the output of the app.
pub type SpeakerAsks = Rc<dyn Fn(Option<AudioDevice>, Command, &mut App)>;

impl Global for Windows {}

impl AudioEngine {
    /// Start the audio, play through the output settings ask for, and follow
    /// settings and devices from then on: this computer's outputs, and the
    /// AirPlay speakers found, connected as the app's pairings say.
    pub(crate) fn start(cx: &mut App) {
        let pairings = Arc::clone(&cx.global::<AppPairings>().0);
        let formats = Arc::new(SpeakerFormats::load(&Folder::of(cx)));
        let (speakers, news) = Speakers::start(pairings, formats).unzip();
        let devices = Devices {
            local: Local::SYSTEM,
            bluetooth: Bluetooth::SYSTEM,
            speakers: speakers.map(Arc::new),
        };
        Self::start_with(devices, cx);
        if let Some((speakers, news)) = Self::speakers(cx).zip(news) {
            speakers.watch(news, cx.global::<Self>().on_devices());
        }
    }

    /// `start`, with outputs from `devices`.
    pub(crate) fn start_with(devices: Devices, cx: &mut App) {
        let time = Time::of(cx.background_executor());
        let settings = cx.global::<Settings>();
        let (events, mut received) = unbounded();
        let engine = Self {
            main: Output::new(settings.audio_output.clone(), "Not started", &events, time),
            others: Vec::new(),
            generation: 0,
            listed: Vec::new(),
            listing: 0,
            shown: 0,
            events,
            devices: Some(Arc::new(devices)),
        };
        cx.set_global(engine);
        Self::reroute(cx);
        Self::list_devices(cx);
        let engine = cx.global::<Self>();
        if let Some(devices) = &engine.devices {
            (devices.local.watch)(engine.on_devices());
        }

        cx.spawn(async move |cx| {
            while let Some(event) = received.next().await {
                if cx.update(|cx| Self::handle(event, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.observe_global::<Settings>(|cx| {
            let wanted = cx.global::<Settings>().audio_output.clone();
            let engine = cx.global_mut::<Self>();
            if wanted == engine.main.wanted {
                return;
            }
            if wanted.wait_for_device != engine.main.wanted.wait_for_device {
                engine.others_wait_for_devices(wanted.wait_for_device);
            }
            // Only whether to wait changed, and the device wanted is
            // playing: nothing to move.
            if wanted.device == engine.main.wanted.device
                && matches!(engine.main.route, Route::Device { missing: None, .. })
            {
                engine.main.wanted = wanted;
                cx.refresh_windows();
                return;
            }
            Self::reroute(cx);
        })
        .detach();
    }

    fn handle(event: Event, cx: &mut App) {
        match event {
            Event::Routed(generation, routed) => {
                let engine = cx.global_mut::<Self>();
                let events = engine.events.clone();
                let Some(devices) = engine.devices.clone() else {
                    return;
                };
                let routed = engine.with_output(generation, |output| {
                    output.routed(routed, &devices, &events)
                });
                if let Some(needs_pin) = routed {
                    cx.refresh_windows();
                    if let Some((device, asks)) = needs_pin {
                        Self::ask_for_pin(device, asks, devices, cx);
                    }
                }
                return;
            }
            Event::FollowedTo(generation, now) => {
                let followed = cx.global_mut::<Self>().with_output(generation, |output| {
                    let Route::Device { playing, .. } = &mut output.route else {
                        return false;
                    };
                    *playing = now;
                    true
                });
                if followed == Some(true) {
                    cx.refresh_windows();
                }
                return;
            }
            Event::Device(generation, DeviceEvent::Followed) => {
                let engine = cx.global_mut::<Self>();
                if engine
                    .with_output(generation, |output| output.follow_default())
                    .is_none()
                {
                    return;
                }
            }
            Event::Device(generation, DeviceEvent::Lost) | Event::Back(generation) => {
                let engine = cx.global_mut::<Self>();
                let other = engine
                    .others()
                    .find(|other| other.output.borrow().generation == generation);
                if engine.main.generation == generation {
                    Self::reroute(cx);
                } else if let Some(other) = other {
                    let wait = engine.main.wanted.wait_for_device;
                    engine.route_other(&other, wait);
                    cx.refresh_windows();
                } else {
                    // About an output since routed again, or closed.
                    return;
                }
            }
            Event::Device(generation, DeviceEvent::Asked(command)) => {
                Self::speaker_asks(generation, command, cx);
                return;
            }
            // Kept by the speaker's own (`speaker_formats::keeping`,
            // `Speakers::open`), never sent on.
            Event::Device(_, DeviceEvent::Settled | DeviceEvent::Volume(_)) | Event::Devices => {}
        }
        Self::list_devices(cx);
    }

    /// The speaker of the output routed as `generation` asks for `command`:
    /// the windows do it, if that output's still routed so.
    fn speaker_asks(generation: u64, command: Command, cx: &mut App) {
        let engine = cx.global::<Self>();
        let device = if engine.main.generation == generation {
            None
        } else {
            let other = engine
                .others()
                .find(|other| other.output.borrow().generation == generation);
            // About an output since routed again, or closed.
            let Some(other) = other else {
                return;
            };
            Some(other.device.clone())
        };
        if let Some(windows) = cx.try_global::<Windows>().cloned() {
            (windows.speaker_asks)(device, command, cx);
        }
    }

    /// Output device `device`, among `devices`, wants the PIN it shows, or
    /// its password, as `asks` says: the windows ask for it.
    fn ask_for_pin(device: AudioDevice, asks: Asks, devices: Arc<Devices>, cx: &mut App) {
        let Some(windows) = cx.try_global::<Windows>().cloned() else {
            return;
        };
        let id = device.id.clone();
        let start: StartPairing = Arc::new(move || devices.pair(&id));
        (windows.ask_for_pin)(device, asks, start, cx);
    }

    /// Tries the picked devices again after a pairing.
    ///
    /// Call this when a device that asked for a PIN is paired. Only the
    /// outputs that do not play through their picked device open it again.
    pub fn retry_after_pairing(cx: &mut App) {
        let engine = cx.global::<Self>();
        if !matches!(engine.main.route, Route::Device { missing: None, .. }) {
            Self::reroute(cx);
        }
        let engine = cx.global_mut::<Self>();
        let wait = engine.main.wanted.wait_for_device;
        for other in engine.others().collect::<Vec<_>>() {
            let route = other.output.borrow().route.clone();
            if !matches!(route, Route::Device { missing: None, .. }) {
                engine.route_other(&other, wait);
            }
        }
        cx.refresh_windows();
    }

    /// Removes output `id` from everything that picked it.
    ///
    /// The output of the app returns to the default device of the system.
    /// Blocks, and windows that follow a screen, return to the output of the
    /// app. This prevents silence while they wait for a device that the user
    /// gave up. For example, the user closed the PIN sheet without pairing, or
    /// removed the pairing in Settings.
    pub fn unpick(id: &str, cx: &mut App) {
        let picked = |pick: Option<&AudioDevice>| pick.is_some_and(|pick| pick.id == id);
        if picked(cx.global::<Settings>().audio_output.device.as_ref()) {
            Settings::update(cx, Save::Now, |settings| {
                settings.audio_output.device = None
            });
        }
        if let Some(windows) = cx.try_global::<Windows>().cloned() {
            (windows.unpick)(id, cx);
        }
    }

    /// What tells it that an output device came or went, from any thread.
    fn on_devices(&self) -> Box<dyn Fn() + Send + Sync> {
        let events = self.events.clone();
        Box::new(move || {
            events.unbounded_send(Event::Devices).ok();
        })
    }

    /// What `then` makes of the output routed as `generation`, if it's
    /// routed so still.
    fn with_output<T>(
        &mut self,
        generation: u64,
        then: impl FnOnce(&mut Output) -> T,
    ) -> Option<T> {
        if self.main.generation == generation {
            return Some(then(&mut self.main));
        }
        let other = self
            .others()
            .find(|other| other.output.borrow().generation == generation)?;
        let mut output = other.output.borrow_mut();
        Some(then(&mut output))
    }

    /// The device outputs blocks and windows play through, as long as
    /// they're held.
    fn others(&self) -> impl Iterator<Item = Rc<DeviceOutput>> + '_ {
        self.others.iter().filter_map(Weak::upgrade)
    }

    /// Play the app's output through what settings ask for, or as near as
    /// there is.
    fn reroute(cx: &mut App) {
        let wanted = cx.global::<Settings>().audio_output.clone();
        let engine = cx.global_mut::<Self>();
        let Some(devices) = engine.devices.clone() else {
            return;
        };
        engine.generation += 1;
        engine.main.route_to(wanted, engine.generation, devices);
        cx.refresh_windows();
    }

    /// Play `other`'s output through its device, or as near as there is,
    /// waiting for it while it isn't connected if `wait`.
    fn route_other(&mut self, other: &DeviceOutput, wait: bool) {
        let Some(devices) = self.devices.clone() else {
            return;
        };
        self.generation += 1;
        let wanted = AudioOutputSettings {
            device: Some(other.device.clone()),
            wait_for_device: wait,
        };
        other
            .output
            .borrow_mut()
            .route_to(wanted, self.generation, devices);
    }

    /// Settings say whether to wait for a device now: the other outputs not
    /// playing through theirs go by it.
    fn others_wait_for_devices(&mut self, wait: bool) {
        for other in self.others().collect::<Vec<_>>() {
            let mut output = other.output.borrow_mut();
            if matches!(output.route, Route::Device { missing: None, .. }) {
                output.wanted.wait_for_device = wait;
            } else {
                drop(output);
                self.route_other(&other, wait);
            }
        }
    }

    /// Connects `device` in the background if it is a paired Bluetooth device
    /// that is not connected.
    ///
    /// Call this each time the user picks a device, for the app or for a
    /// block, also if it was picked before. The sound moves to the device when
    /// its output is ready. Nothing else connects a Bluetooth device.
    pub fn connect_bluetooth(device: &AudioDevice, cx: &App) {
        let Some(devices) = cx
            .try_global::<Self>()
            .and_then(|engine| engine.devices.clone())
        else {
            return;
        };
        let id = device.id.clone();
        Hooked::bringing();
        let brought = Hooked::brought;
        std::thread::Builder::new()
            .name("bluetooth connect".into())
            .spawn(move || {
                devices.bring(&id);
                brought();
            })
            .inspect_err(|err| {
                brought();
                log::warn!("can't connect {}: {err}", device.name);
            })
            .ok();
    }

    /// Returns a lease on the output of `device`, for a block or for a window
    /// that follows a screen.
    ///
    /// All leases on the same device share one output. The first lease opens
    /// it, and it closes when the last lease is dropped. Returns `None` if the
    /// audio engine is not started.
    pub fn lease(device: &AudioDevice, cx: &mut App) -> Option<OutputLease> {
        if !cx.has_global::<Self>() {
            return None;
        }
        let settings = cx.global::<Settings>().clone();
        let time = Time::of(cx.background_executor());
        let engine = cx.global_mut::<Self>();
        engine.others.retain(|other| other.strong_count() > 0);
        let held = engine.others().find(|other| other.device.id == device.id);
        let output = match held {
            Some(output) => output,
            None => {
                let wanted = AudioOutputSettings {
                    device: Some(device.clone()),
                    ..settings.audio_output.clone()
                };
                let why = if engine.devices.is_none() {
                    "Silent in tests"
                } else {
                    "Not started"
                };
                let output = Rc::new(DeviceOutput {
                    device: device.clone(),
                    output: RefCell::new(Output::new(wanted, why, &engine.events, time)),
                });
                engine.others.push(Rc::downgrade(&output));
                engine.route_other(&output, settings.audio_output.wait_for_device);
                output
            }
        };
        let mixer = output.output.borrow().mixer.clone();
        cx.refresh_windows();
        Some(OutputLease { output, mixer })
    }

    /// Sets what an AirPlay speaker shows about the media that plays.
    ///
    /// `now` goes to the output of `device`, or to the output of the app if
    /// `device` is `None`. All other outputs show nothing.
    pub fn show(device: Option<&AudioDevice>, now: Option<NowPlaying>, cx: &App) {
        let Some(engine) = cx.try_global::<Self>() else {
            return;
        };
        let main = device.is_none();
        engine.main.show(now.as_ref().filter(|_| main));
        for other in engine.others() {
            let here = device.is_some_and(|device| device.id == other.device.id);
            (other.output.borrow()).show(now.as_ref().filter(|_| here));
        }
    }

    /// Returns what the speaker of an output shows. `None` as `device` is the
    /// output of the app.
    #[cfg(test)]
    pub fn shown(device: Option<&AudioDevice>, cx: &App) -> Option<NowPlaying> {
        let engine = cx.try_global::<Self>()?;
        let Some(device) = device else {
            return engine.main.now.borrow().clone();
        };
        let other = engine.others().find(|other| other.device.id == device.id)?;
        let output = other.output.borrow();
        output.now.borrow().clone()
    }

    /// Updates the list of output devices in the background.
    ///
    /// Settings, the Audio menu and the cast menu show this list. The windows
    /// are drawn again if it changed.
    pub fn list_devices(cx: &mut App) {
        let Some(devices) = cx
            .try_global::<Self>()
            .and_then(|engine| engine.devices.clone())
        else {
            return;
        };
        let list = cx.global_mut::<Self>().start_listing();
        let task = cx.background_spawn(async move { devices.list() });
        cx.spawn(async move |cx| {
            let devices = task.await;
            cx.update(|cx| {
                if cx.global_mut::<Self>().take_listed(list, devices) {
                    cx.refresh_windows();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Count a list of the output devices started: which it is.
    fn start_listing(&mut self) -> u64 {
        self.listing += 1;
        self.listing
    }

    /// Take `devices`, as list `list` found them, unless a list started
    /// after it is taken already, which found them since; whether they're
    /// not as they were.
    fn take_listed(&mut self, list: u64, devices: Vec<DeviceInfo>) -> bool {
        if list < self.shown {
            return false;
        }
        self.shown = list;
        if self.listed == devices {
            return false;
        }
        self.listed = devices;
        true
    }

    /// The AirPlay speakers, while it looks for them.
    pub(super) fn speakers(cx: &App) -> Option<Arc<Speakers>> {
        cx.try_global::<Self>()?.devices.as_ref()?.speakers.clone()
    }

    /// Have the outputs playing through output `id` open it again, as it
    /// can't be played through now.
    pub(super) fn reopen(id: &str, cx: &mut App) {
        let picked = cx.global::<Settings>().audio_output.device.as_ref();
        if picked.is_some_and(|device| device.id == id) {
            Self::reroute(cx);
        }
        let engine = cx.global_mut::<Self>();
        let wait = engine.main.wanted.wait_for_device;
        let theirs: Vec<_> = engine
            .others()
            .filter(|other| other.device.id == id)
            .collect();
        for other in theirs {
            engine.route_other(&other, wait);
        }
        cx.refresh_windows();
    }

    /// Returns the mixer of the app's output, or `None` if the audio engine is
    /// not started.
    pub fn mixer(cx: &App) -> Option<Arc<Mixer>> {
        Some(cx.try_global::<Self>()?.main.mixer.clone())
    }

    /// Returns the output devices from the last update of the list.
    pub fn devices(cx: &App) -> &[DeviceInfo] {
        cx.try_global::<Self>().map_or(&[], |engine| &engine.listed)
    }

    /// Returns where the sound of the app goes, or `None` if the audio engine
    /// is not started.
    pub fn route(cx: &App) -> Option<&Route> {
        cx.try_global::<Self>().map(|engine| &engine.main.route)
    }

    /// Returns a short text for the user that says where the sound of the app
    /// goes.
    pub fn device_description(cx: &App) -> String {
        described(Self::route(cx))
    }

    /// Returns a short description of each output and the number of players
    /// that it mixes.
    ///
    /// The output of the app is first. Only debug builds have this function.
    #[cfg(debug_assertions)]
    pub fn outputs(cx: &App) -> Vec<(String, usize)> {
        let Some(engine) = cx.try_global::<Self>() else {
            return Vec::new();
        };
        let main = &engine.main;
        let mut outputs = vec![(described(Some(&main.route)), main.mixer.source_count())];
        outputs.extend(engine.others().map(|other| {
            let output = other.output.borrow();
            (described(Some(&output.route)), output.mixer.source_count())
        }));
        outputs
    }
}

/// Where an output's sound goes, as `route` has it, in a few words.
fn described(route: Option<&Route>) -> String {
    match route {
        Some(Route::Device { playing, .. }) => {
            format!("{} · {} kHz", playing.name, playing.rate as f32 / 1000.0)
        }
        Some(Route::Waiting(name)) => format!("Nothing, until {name} is connected"),
        Some(Route::Unavailable(why)) => format!("Unavailable: {why}"),
        Some(Route::Opening(name)) => format!("Opening {name}…"),
        None => "Unavailable".into(),
    }
}

impl Output {
    /// One playing nowhere until routed, for `wanted`, with a device thread
    /// of its own, which says through `events` where it routed it. Playing
    /// nowhere, it keeps `time`.
    fn new(
        wanted: AudioOutputSettings,
        why: &str,
        events: &UnboundedSender<Event>,
        time: Time,
    ) -> Self {
        let mixer = output::mixer(time);
        let (device, requests) = mpsc::channel();
        // Without it, routing it says so.
        std::thread::Builder::new()
            .name("audio device".into())
            .spawn({
                let mixer = mixer.clone();
                let events = events.clone();
                move || device_thread(mixer, requests, events)
            })
            .inspect_err(|err| log::error!("can't start an audio output: {err}"))
            .ok();
        Self {
            mixer,
            now: RefCell::default(),
            device,
            route: Route::Unavailable(why.into()),
            wanted,
            generation: 0,
            watch: None,
        }
    }

    /// Have an AirPlay speaker it plays through show that `now` plays.
    fn show(&self, now: Option<&NowPlaying>) {
        if self.now.borrow().as_ref() != now {
            self.now.replace(now.cloned());
            // Without its thread, it plays through none.
            let _ = self.device.send(Request::Show(now.cloned()));
        }
    }

    /// Play through `wanted`, or as near as there is, opening devices from
    /// `devices`, as routing `generation`, which events about it name. Its
    /// device thread opens them, and until it says where it routed it
    /// (`routed`), it plays nowhere.
    fn route_to(&mut self, wanted: AudioOutputSettings, generation: u64, devices: Arc<Devices>) {
        self.generation = generation;
        self.watch = None;
        let name = wanted
            .device
            .as_ref()
            .map_or_else(|| "the system default".into(), |device| device.name.clone());
        let asked = self.device.send(Request::Route {
            wanted: wanted.clone(),
            generation,
            devices,
        });
        self.route = match asked {
            Ok(()) => Route::Opening(name),
            Err(_) => Route::Unavailable("the audio output didn't start".into()),
        };
        self.wanted = wanted;
    }

    /// Its device thread routed it, as `routed`: it looks among `devices`
    /// for the device wanted, telling `events` once it is back, if it must.
    /// The device wanted, if it wants its PIN or its password, and which.
    fn routed(
        &mut self,
        routed: Routed,
        devices: &Arc<Devices>,
        events: &UnboundedSender<Event>,
    ) -> Option<(AudioDevice, Asks)> {
        self.route = routed.route;
        self.watch = routed
            .watch
            .map(|watch| Watch::start(watch, self.generation, Arc::clone(devices), events.clone()));
        routed.needs_pin
    }

    /// The system's default output changed, and the stream with it: its
    /// device thread says what it plays through now.
    fn follow_default(&self) {
        let _ = self.device.send(Request::FollowDefault(self.generation));
    }
}

fn unavailable(err: &OpenError) -> String {
    match err {
        OpenError::Missing => "no audio output".into(),
        OpenError::NeedsPin | OpenError::NeedsPassword => err.to_string(),
        OpenError::Failed(err) => format!("{err:#}"),
    }
}

/// Looks, on a thread of its own, for the device that couldn't be played
/// through (`None`: the system's default) to be back, and says so once.
/// Stops when dropped.
struct Watch {
    stop: Arc<AtomicBool>,
}

impl Watch {
    fn start(
        watch: WatchFor,
        generation: u64,
        devices: Arc<Devices>,
        events: UnboundedSender<Event>,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        // One that is there but wouldn't play is only tried again later.
        let WatchFor { id, missing } = watch;
        let stopped = stop.clone();
        std::thread::Builder::new()
            .name("audio device watch".into())
            .spawn(move || {
                let mut waited = Duration::ZERO;
                loop {
                    std::thread::sleep(LOOK_EVERY);
                    if stopped.load(Ordering::Relaxed) {
                        return;
                    }
                    waited += LOOK_EVERY;
                    let back = if missing {
                        devices.is_connected(id.as_deref())
                    } else {
                        waited >= RETRY_AFTER
                    };
                    if back {
                        let _ = events.unbounded_send(Event::Back(generation));
                        return;
                    }
                }
            })
            .inspect_err(|err| log::warn!("can't watch for the audio device: {err}"))
            .ok();
        Self { stop }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The hooks the audio engine calls: none, but in a test.
#[cfg(not(test))]
type Hooked = Unhooked;
#[cfg(test)]
use hooks::Hooked;

impl Hooks for Unhooked {}

/// What the audio engine tells a test.
trait Hooks {
    /// A Bluetooth device is to be connected.
    fn bringing() {}

    /// It's connected, or it couldn't be.
    fn brought() {}
}

#[cfg(test)]
#[path = "tests/audio_hooks.rs"]
pub(crate) mod hooks;

#[cfg(test)]
#[path = "tests/audio.rs"]
mod tests;
