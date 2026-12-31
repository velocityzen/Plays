//! Casts a block to a TV, a speaker or another Plays.
//!
//! Each protocol is a [`Target`], which finds devices and connects to one of
//! them. The connection is a [`target::Session`], which plays the media that
//! the stream server serves.
//!
//! [`Casting`] keeps the protocols, the devices that they have found, and the
//! stream server. Only the protocols that are on in Settings look for devices.
//! A block that casts has a [`Link`], which drives its device in a separate
//! task. Work that waits for a device or for the keychain runs where a
//! [`Spawner`] says, so it does not block the windows.

pub mod airplay;
pub mod certificates;
pub mod chromecast;
pub mod computer;
pub mod dlna;
#[cfg(test)]
pub mod fake;
pub mod hls_only;
mod link;
pub mod listed;
mod loudness;
pub mod pairing;
pub mod pairing_view;
pub mod pairings;
pub mod plays;
pub mod plays_pairings;
pub mod roon;
pub mod roon_servers;
mod session;
pub mod spawner;
pub mod target;

use std::cell::RefCell;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use gpui::{App, BorrowAppContext, Global, Task};
use media::decoder::{Downloads, OpenedAgain, open_again};
use network::events::Receiver;
use parking_lot::Mutex;
use peers::Capabilities;
use stream_server::{Opener, Served, Server};

pub use certificates::Certificates;
pub use hls_only::HlsOnly;
pub use link::{Changes, Ends, Link, Phase, Request, SubtitleChoice};
pub use pairings::{AppPairings, Pairings};
pub use plays_pairings::{AppPlaysPairings, PlaysPairings};
pub use roon_servers::{AppRoonServers, RoonServers};
pub use spawner::Spawner;
pub use target::{Device, Error, Holds, Protocol, Shows, Target};

use listed::{Bell, Rang};

use crate::hooks::changed;
use crate::settings::Settings;

/// The tasks that stop the devices of windows that are already closed.
///
/// The app waits for these tasks before it quits, because closing the last
/// window can quit the app.
#[derive(Default)]
pub struct Stopping(Vec<Task<()>>);

impl Global for Stopping {}

impl Stopping {
    /// Adds tasks for the app to wait for.
    pub fn add(tasks: Vec<Task<()>>, cx: &mut App) {
        cx.default_global::<Self>().0.extend(tasks);
    }

    /// Takes all tasks, and leaves none.
    pub fn take(cx: &mut App) -> Vec<Task<()>> {
        std::mem::take(&mut cx.default_global::<Self>().0)
    }
}

/// How long after the first news of a device the list is made again: with
/// what's heard of others meanwhile, as devices are found many at once, and
/// what's said of one may change in a moment.
const DEVICES_SETTLE: Duration = Duration::from_millis(100);

/// Let go of a target that has stopped looking, away from the windows, as
/// `spawner` says: it waits for its threads to end as it goes, which can
/// take a second, and the windows would stop drawing meanwhile. A cast to
/// one of its devices keeps it until the cast ends. In a test, stopped is
/// a change.
fn let_go(target: Arc<dyn Target>, spawner: Spawner) {
    let protocol = target.kind().name();
    let spawned = spawner.spawn("cast stop looking", protocol, move || {
        drop(target);
        changed();
    });
    if let Err(err) = spawned {
        log::warn!("cast: no thread to stop looking on, so it stops here: {err}");
    }
}

/// Starts to look for the devices of a protocol, which ring the bell.
type Start = dyn Fn(Bell) -> Result<Arc<dyn Target>, String>;

/// A protocol, and the function that starts to look for its devices.
pub struct Looker {
    pub protocol: Protocol,
    start: Box<Start>,
}

impl Looker {
    /// Creates a looker, which does not look for devices yet.
    ///
    /// `start` starts to look, and returns the target. The target rings the
    /// bell each time that its devices change. If `start` fails, it returns the
    /// reason as text for the user.
    pub fn new(
        protocol: Protocol,
        start: impl Fn(Bell) -> Result<Arc<dyn Target>, String> + 'static,
    ) -> Self {
        Self {
            protocol,
            start: Box::new(start),
        }
    }
}

/// What Plays stores about the devices that it casts to.
///
/// This includes the pairings with AirPlay receivers and other Plays, the
/// certificates of Cast devices, and the Roon Servers that let Plays in.
#[derive(Clone)]
pub struct Known {
    pub pairings: Arc<Pairings>,
    pub certificates: Arc<Certificates>,
    pub plays: Arc<PlaysPairings>,
    pub roon: Arc<RoonServers>,
    /// The AirPlay TVs that get only HLS (HTTP Live Streaming, which is media
    /// in short segments with a playlist).
    pub hls_only: Arc<HlsOnly>,
}

/// Returns the protocols that Plays casts with. They use `known` to connect to
/// devices.
pub fn protocols(known: Known) -> Vec<Looker> {
    let Known {
        pairings,
        certificates,
        plays,
        roon,
        hls_only,
    } = known;
    vec![
        Looker::new(Protocol::Chromecast, move |bell| {
            let target = chromecast::ChromecastTarget::start(Arc::clone(&certificates), bell)
                .map_err(|err| format!("can't look for Cast devices: {err}"))?;
            Ok(Arc::new(target))
        }),
        Looker::new(Protocol::Dlna, |bell| {
            let target = dlna::DlnaTarget::start(bell)
                .map_err(|err| format!("can't look for DLNA renderers: {err}"))?;
            Ok(Arc::new(target))
        }),
        Looker::new(Protocol::AirPlay, move |bell| {
            let target =
                airplay::AirPlayTarget::start(Arc::clone(&pairings), Arc::clone(&hls_only), bell)
                    .map_err(|err| format!("can't look for AirPlay receivers: {err}"))?;
            Ok(Arc::new(target))
        }),
        Looker::new(Protocol::Plays, move |bell| {
            let target = plays::PlaysTarget::start(Arc::clone(&plays), bell)
                .map_err(|err| format!("can't look for other Plays: {err}"))?;
            Ok(Arc::new(target))
        }),
        Looker::new(Protocol::Roon, move |bell| {
            let target = roon::RoonTarget::start(Arc::clone(&roon), bell)
                .map_err(|err| format!("can't look for Roon Servers: {err}"))?;
            Ok(Arc::new(target))
        }),
    ]
}

/// Whether a protocol looks for devices.
#[derive(Clone, PartialEq, Debug)]
pub enum Looking {
    /// The protocol is off in Settings.
    Off,
    On,
    /// The protocol is on, but it failed to start for this reason.
    Failed(String),
}

/// A protocol, and its target while it's on: looking, or why it can't.
struct Kept {
    looker: Looker,
    target: Option<Result<Arc<dyn Target>, String>>,
}

impl Kept {
    fn looking(&self) -> Looking {
        match &self.target {
            None => Looking::Off,
            Some(Ok(_)) => Looking::On,
            Some(Err(why)) => Looking::Failed(why.clone()),
        }
    }

    fn target(&self) -> Option<&Arc<dyn Target>> {
        self.target.as_ref()?.as_ref().ok()
    }
}

/// The casting protocols, the devices that they have found, and the casts that
/// the stream servers serve.
pub struct Casting {
    protocols: Vec<Kept>,
    /// What the targets had found when last asked, by name.
    devices: Vec<Device>,
    /// Rung by each target as what it has found changes.
    bell: Bell,
    /// Hears it, until watched.
    rung: Option<Receiver<Rang>>,
    /// What the servers of all links serve. Each link has its own server, as
    /// casts share nothing there.
    served: Arc<Mutex<Served>>,
    /// Where each of the servers listens.
    address: SocketAddr,
    /// The links that have not ended yet, each waited for by the next to its
    /// device.
    ends: RefCell<Ends>,
    /// Where protocols stop looking and pairing goes on.
    spawner: Spawner,
}

impl Global for Casting {}

/// The id that this Plays announces itself with, once it did. It stays after
/// the announcement ends, as that is still heard for a moment then.
struct OwnId(String);

impl Global for OwnId {}

impl Casting {
    /// Creates the casting state. No protocol looks for devices until
    /// [`look_as_set`](Self::look_as_set) or [`watch`](Self::watch) runs.
    ///
    /// Each cast has a stream server, which does not listen at every address
    /// of this computer. It listens only at the address where the device
    /// reaches this computer, over IPv4 or IPv6.
    pub fn new(lookers: Vec<Looker>) -> Self {
        let kept = lookers
            .into_iter()
            .map(|looker| Kept {
                looker,
                target: None,
            })
            .collect();
        Self::serving_on(kept, SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0))
    }

    fn serving_on(protocols: Vec<Kept>, address: SocketAddr) -> Self {
        let (bell, rung) = Bell::new();
        let mut casting = Self {
            protocols,
            devices: Vec::new(),
            bell,
            rung: Some(rung),
            served: Arc::default(),
            address,
            ends: RefCell::default(),
            spawner: Spawner::Threads,
        };
        casting.devices = casting.found(None);
        casting
    }

    /// Returns where work that waits runs.
    ///
    /// In the app, each piece of work runs on its own thread. This is also the
    /// result if casting is not set up.
    pub fn spawner(cx: &App) -> Spawner {
        cx.try_global::<Self>()
            .map_or(Spawner::Threads, |casting| casting.spawner)
    }

    /// Starts the protocols that are on in Settings, and stops the others.
    ///
    /// The devices of a stopped protocol are no longer listed, but a cast to
    /// one of them continues. A protocol that failed to start tries again
    /// after the user turns it off and on.
    pub fn look_as_set(cx: &mut App) {
        let set = &cx.global::<Settings>().casting;
        let Some(casting) = cx.try_global::<Self>() else {
            return;
        };
        if casting
            .protocols
            .iter()
            .all(|kept| kept.target.is_some() == set.looks_with(kept.looker.protocol))
        {
            return;
        }
        let set = set.clone();
        cx.update_global::<Self, _>(|casting, cx| {
            for kept in &mut casting.protocols {
                let on = set.looks_with(kept.looker.protocol);
                if !on {
                    if let Some(Ok(target)) = kept.target.take() {
                        let_go(target, casting.spawner);
                    }
                } else if kept.target.is_none() {
                    let started = (kept.looker.start)(casting.bell.clone());
                    if let Err(why) = &started {
                        log::warn!("{why}");
                    }
                    kept.target = Some(started);
                }
            }
            casting.devices = casting.found(Self::own_id(cx));
        });
    }

    /// Returns each protocol, and whether it looks for devices.
    pub fn protocols(cx: &App) -> Vec<(Protocol, Looking)> {
        cx.try_global::<Self>().map_or_else(Vec::new, |casting| {
            casting
                .protocols
                .iter()
                .map(|kept| (kept.looker.protocol, kept.looking()))
                .collect()
        })
    }

    /// A server for one link, which listens only while one of its casts has a
    /// URL of it.
    fn server(&self) -> Server {
        let served = Arc::clone(&self.served);
        Server::on(self.address, move |work| work(&mut served.lock())).with_openers(opener)
    }

    /// Returns the current load of the stream servers.
    #[cfg(debug_assertions)]
    pub fn load(cx: &App) -> stream_server::Load {
        cx.try_global::<Self>()
            .map(|casting| casting.served.lock().load())
            .unwrap_or_default()
    }

    /// Returns the devices found, sorted by name.
    pub fn devices(cx: &App) -> &[Device] {
        cx.try_global::<Self>()
            .map_or(&[], |casting| casting.devices.as_slice())
    }

    /// Returns the devices that a block can cast to, if its file holds
    /// `holds`.
    ///
    /// - Devices that show video are always included.
    /// - Speakers are included if the file has sound. A video then sends only
    ///   its sound to them.
    /// - Music players are included only for a song.
    pub fn devices_for(cx: &App, holds: Holds) -> Vec<Device> {
        Self::devices(cx)
            .iter()
            .filter(|device| device.shows.takes(holds))
            .cloned()
            .collect()
    }

    /// Leaves the Plays with this `id` out of the devices, because it is this
    /// Plays itself. A cast to it would play here again.
    ///
    /// Call this when this Plays announces itself.
    pub fn leave_out(id: &str, cx: &mut App) {
        cx.set_global(OwnId(id.to_owned()));
        Self::refresh(cx);
    }

    fn own_id(cx: &App) -> Option<&str> {
        cx.try_global::<OwnId>().map(|own| own.0.as_str())
    }

    /// What the targets have found, but this Plays itself, which has the id
    /// `own`.
    fn found(&self, own: Option<&str>) -> Vec<Device> {
        let mut devices: Vec<Device> = self
            .protocols
            .iter()
            .filter_map(Kept::target)
            .flat_map(|target| target.devices())
            .filter(|device| device.kind != Protocol::Plays || Some(device.id.as_str()) != own)
            .collect();
        told_apart(&mut devices);
        devices.sort_by_cached_key(|device| (device.name.to_lowercase(), device.kind));
        devices
    }

    /// Asks the protocols which devices they have found, and updates the list.
    /// Observers are notified if the list changed.
    pub fn refresh(cx: &mut App) {
        let Some(casting) = cx.try_global::<Self>() else {
            return;
        };
        let found = casting.found(Self::own_id(cx));
        if found != casting.devices {
            cx.global_mut::<Self>().devices = found;
        }
    }

    /// Starts the protocols that are on in Settings, and follows later changes
    /// of Settings.
    ///
    /// It also updates the list of devices when they change. Call it once.
    pub fn watch(cx: &mut App) {
        Self::look_as_set(cx);
        cx.observe_global::<Settings>(Self::look_as_set).detach();
        let rung = (cx.try_global::<Self>().is_some())
            .then(|| cx.global_mut::<Self>().rung.take())
            .flatten();
        let Some(mut rung) = rung else {
            return;
        };
        cx.spawn(async move |cx| {
            while rung.recv().await.is_some() {
                cx.background_executor().timer(DEVICES_SETTLE).await;
                // Heard meanwhile, it's of what the list has then.
                let _ = rung.try_recv();
                if cx.update(Self::refresh).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Starts to cast `request` to `device`.
    ///
    /// This returns at once. The link connects, serves the media and loads it
    /// in its own task. Returns an error if casting is not set up, or if the
    /// protocol of `device` does not run.
    pub fn start_cast(cx: &App, device: &Device, request: Request) -> Result<Link, String> {
        let target = Self::target(cx, device)?;
        let casting = cx.global::<Self>();
        let executor = cx.background_executor();
        Ok(Link::start(
            target,
            device.clone(),
            casting.server(),
            request,
            &mut casting.ends.borrow_mut(),
            executor,
        ))
    }

    /// Returns what `device` says that it can do. Only another Plays says
    /// this, so the result is `None` for all other devices.
    pub fn capabilities(cx: &App, device: &Device) -> Option<Capabilities> {
        Self::target(cx, device).ok()?.capabilities(device)
    }

    /// Trusts the certificate that `device` shows next, whatever it is.
    ///
    /// Call this only if the user agreed to it after a connection failed with
    /// [`Error::Changed`]. Returns an error in the same cases as
    /// [`target`](Self::target).
    pub fn trust(cx: &App, device: &Device) -> Result<(), String> {
        Self::target(cx, device)?.trust(device);
        Ok(())
    }

    /// Returns the target for the protocol of `device`.
    ///
    /// Returns an error if casting is not set up, or if the protocol does not
    /// look for devices.
    pub fn target(cx: &App, device: &Device) -> Result<Arc<dyn Target>, String> {
        let casting = cx
            .try_global::<Self>()
            .ok_or_else(|| "casting isn't set up".to_owned())?;
        casting
            .protocols
            .iter()
            .filter_map(Kept::target)
            .find(|target| target.kind() == device.kind)
            .cloned()
            .ok_or_else(|| format!("{} devices can't be reached", device.kind))
    }
}

/// Devices of one protocol sharing a name, each named with its address
/// too: anyone on the network can give a device of theirs another's name,
/// as UPnP's renderers can, to be cast to in its place.
fn told_apart(devices: &mut [Device]) {
    let shared: Vec<bool> = devices
        .iter()
        .map(|device| {
            let alike = |other: &&Device| other.kind == device.kind && other.name == device.name;
            devices.iter().filter(alike).count() > 1
        })
        .collect();
    for (device, shared) in devices.iter_mut().zip(shared) {
        if shared {
            device.name = format!("{} ({})", device.name, device.address.ip());
        }
    }
}

/// What opens what a cast of the stream server's plays, as Plays opens what
/// it plays: an HLS stream's playlists read by Plays, in its best version,
/// never by FFmpeg. What's downloaded of one is kept for a while, for the
/// cast's other reads of it.
fn opener() -> Opener {
    let downloads = Arc::new(Downloads::default());
    Opener::new(move |source, place, stopped| {
        let (source, certificates) = match source {
            stream_server::Source::File(path) => (
                media::source::Source::File(path.clone()),
                media::Certificates::default(),
            ),
            stream_server::Source::Stream {
                url, certificate, ..
            } => {
                let told = certificate.iter().map(|told| (url.clone(), told.clone()));
                (media::source::Source::Url(url.clone()), told.collect())
            }
        };
        let place = place.map(|place| media::decoder::Place {
            picture: place.picture,
            sound: place.sound,
        });
        let opened = open_again(&source, &certificates, place, &downloads, move || stopped());
        opened.map(cast_from).map_err(|err| format!("{err:#}"))
    })
}

/// What the media crate `opened`, as the stream server has it.
fn cast_from(opened: OpenedAgain) -> stream_server::Opened {
    stream_server::Opened {
        input: opened.input,
        listed: opened.listed.map(|listed| stream_server::Listed {
            starts: listed.starts,
            independent: listed.independent,
        }),
        placed: opened.placed,
    }
}

#[cfg(test)]
#[path = "tests/mod_hooks.rs"]
mod hooks;

#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;
