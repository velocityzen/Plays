//! Casting a block to a TV or a speaker. Each protocol is a `Target`, which
//! finds devices and connects to one for a `Session` that plays what the
//! stream server serves. `Casting` keeps the protocols, looking with those
//! Settings have on, the devices they have found, and the stream server,
//! started for the first cast; a block's `Link` drives its device in a
//! task of its own. Work that waits away from the windows goes where a
//! `Spawner` says.

pub mod airplay;
pub mod certificates;
pub mod chromecast;
pub mod computer;
pub mod dlna;
#[cfg(test)]
pub mod fake;
pub mod hls_only;
mod link;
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

use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use gpui::{App, BorrowAppContext, Global, Task};
use media::decoder::{Downloads, OpenedAgain, open_again};
use peers::Capabilities;
use stream_server::{Opener, Server};

pub use certificates::Certificates;
pub use hls_only::HlsOnly;
pub use link::{Changes, Link, Phase, Request, SubtitleChoice};
pub use pairings::{AppPairings, Pairings};
pub use plays_pairings::{AppPlaysPairings, PlaysPairings};
pub use roon_servers::{AppRoonServers, RoonServers};
pub use spawner::Spawner;
pub use target::{Device, Error, Holds, Protocol, Shows, Target};

use crate::hooks::changed;
use crate::settings::Settings;

/// The tasks stopping devices cast to from windows already closed, for
/// the app to wait for as it quits, as closing the last window quits it.
#[derive(Default)]
pub struct Stopping(Vec<Task<()>>);

impl Global for Stopping {}

impl Stopping {
    pub fn add(tasks: Vec<Task<()>>, cx: &mut App) {
        cx.default_global::<Self>().0.extend(tasks);
    }

    pub fn take(cx: &mut App) -> Vec<Task<()>> {
        std::mem::take(&mut cx.default_global::<Self>().0)
    }
}

/// How often the targets are asked what they have found.
const DEVICES_POLL: Duration = Duration::from_secs(1);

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

/// A protocol Plays casts with, and how it starts looking for devices.
pub struct Looker {
    pub protocol: Protocol,
    start: Box<dyn Fn() -> Result<Arc<dyn Target>, String>>,
}

impl Looker {
    pub fn new(
        protocol: Protocol,
        start: impl Fn() -> Result<Arc<dyn Target>, String> + 'static,
    ) -> Self {
        Self {
            protocol,
            start: Box::new(start),
        }
    }
}

/// What Plays keeps of the devices it casts to: AirPlay receivers'
/// pairings, the certificates Cast devices showed, the other Plays paired
/// with, and the Roon Servers it's enabled in.
#[derive(Clone)]
pub struct Known {
    pub pairings: Arc<Pairings>,
    pub certificates: Arc<Certificates>,
    pub plays: Arc<PlaysPairings>,
    pub roon: Arc<RoonServers>,
    /// The AirPlay TVs given HLS alone.
    pub hls_only: Arc<HlsOnly>,
}

/// The protocols Plays casts with, connecting as what's `known` says.
pub fn protocols(known: Known) -> Vec<Looker> {
    let Known {
        pairings,
        certificates,
        plays,
        roon,
        hls_only,
    } = known;
    vec![
        Looker::new(Protocol::Chromecast, move || {
            let target = chromecast::ChromecastTarget::start(Arc::clone(&certificates))
                .map_err(|err| format!("can't look for Cast devices: {err}"))?;
            Ok(Arc::new(target))
        }),
        Looker::new(Protocol::Dlna, || {
            let target = dlna::DlnaTarget::start()
                .map_err(|err| format!("can't look for DLNA renderers: {err}"))?;
            Ok(Arc::new(target))
        }),
        Looker::new(Protocol::AirPlay, move || {
            let target =
                airplay::AirPlayTarget::start(Arc::clone(&pairings), Arc::clone(&hls_only))
                    .map_err(|err| format!("can't look for AirPlay receivers: {err}"))?;
            Ok(Arc::new(target))
        }),
        Looker::new(Protocol::Plays, move || {
            let target = plays::PlaysTarget::start(Arc::clone(&plays))
                .map_err(|err| format!("can't look for other Plays: {err}"))?;
            Ok(Arc::new(target))
        }),
        Looker::new(Protocol::Roon, move || {
            let target = roon::RoonTarget::start(Arc::clone(&roon))
                .map_err(|err| format!("can't look for Roon Servers: {err}"))?;
            Ok(Arc::new(target))
        }),
    ]
}

/// Whether a protocol is looking for devices.
#[derive(Clone, PartialEq, Debug)]
pub enum Looking {
    /// Turned off in Settings.
    Off,
    On,
    /// On, but it couldn't start, for this reason.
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

pub struct Casting {
    protocols: Vec<Kept>,
    /// What the targets had found when last asked, by name.
    devices: Vec<Device>,
    /// The stream server, which listens only while a cast has a URL of it.
    server: Arc<Server>,
    /// Where protocols stop looking and pairing goes on.
    spawner: Spawner,
}

impl Global for Casting {}

impl Casting {
    /// None of `protocols` looking yet, until `look_as_set`. The stream
    /// server listens at the address each device reaches this computer
    /// at, over IPv4 or IPv6, not at every address it has: while a cast
    /// there is served from it.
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
        let mut casting = Self {
            protocols,
            devices: Vec::new(),
            server: Arc::new(Server::on(address).opening(opener)),
            spawner: Spawner::Threads,
        };
        casting.devices = casting.found();
        casting
    }

    /// Where work that waits goes: as casting says, which in the app is on
    /// threads of its own, and on threads where casting isn't set up.
    pub fn spawner(cx: &App) -> Spawner {
        cx.try_global::<Self>()
            .map_or(Spawner::Threads, |casting| casting.spawner)
    }

    /// Start the protocols Settings have on looking, and stop those off,
    /// their devices no longer found, away from the windows (`let_go`). A
    /// cast to one goes on; one that couldn't start tries again when turned
    /// off and on.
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
        cx.update_global::<Self, _>(|casting, _| {
            for kept in &mut casting.protocols {
                let on = set.looks_with(kept.looker.protocol);
                if !on {
                    if let Some(Ok(target)) = kept.target.take() {
                        let_go(target, casting.spawner);
                    }
                } else if kept.target.is_none() {
                    let started = (kept.looker.start)();
                    if let Err(why) = &started {
                        log::warn!("{why}");
                    }
                    kept.target = Some(started);
                }
            }
            casting.devices = casting.found();
        });
    }

    /// Each protocol, and whether it's looking.
    pub fn protocols(cx: &App) -> Vec<(Protocol, Looking)> {
        cx.try_global::<Self>().map_or_else(Vec::new, |casting| {
            casting
                .protocols
                .iter()
                .map(|kept| (kept.looker.protocol, kept.looking()))
                .collect()
        })
    }

    /// How much the stream server serves now.
    #[cfg(debug_assertions)]
    pub fn load(cx: &App) -> stream_server::Load {
        cx.try_global::<Self>()
            .map(|casting| casting.server.load())
            .unwrap_or_default()
    }

    /// The devices found, by name.
    pub fn devices(cx: &App) -> &[Device] {
        cx.try_global::<Self>()
            .map_or(&[], |casting| casting.devices.as_slice())
    }

    /// The devices a block whose file `holds` this can cast to: those that
    /// show video, for one with sound speakers too, which a video sends its
    /// sound to, and for a song, music players.
    pub fn devices_for(cx: &App, holds: Holds) -> Vec<Device> {
        Self::devices(cx)
            .iter()
            .filter(|device| device.shows.takes(holds))
            .cloned()
            .collect()
    }

    fn found(&self) -> Vec<Device> {
        let mut devices: Vec<Device> = self
            .protocols
            .iter()
            .filter_map(Kept::target)
            .flat_map(|target| target.devices())
            .collect();
        told_apart(&mut devices);
        devices.sort_by_cached_key(|device| (device.name.to_lowercase(), device.kind));
        devices
    }

    /// Ask the targets what they have found now; observers hear of a
    /// change.
    pub fn refresh(cx: &mut App) {
        let Some(casting) = cx.try_global::<Self>() else {
            return;
        };
        let found = casting.found();
        if found != casting.devices {
            cx.global_mut::<Self>().devices = found;
        }
    }

    /// Look with the protocols Settings have on, as they change, and keep
    /// the devices found up to date.
    pub fn watch(cx: &mut App) {
        Self::look_as_set(cx);
        cx.observe_global::<Settings>(Self::look_as_set).detach();
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(DEVICES_POLL).await;
                if cx.update(Self::refresh).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Start casting `request` to `device`: connecting, serving and
    /// loading go on in the link's task.
    pub fn link(cx: &App, device: &Device, request: Request) -> Result<Link, String> {
        let target = Self::target(cx, device)?;
        let server = Arc::clone(&cx.global::<Self>().server);
        let executor = cx.background_executor();
        Ok(Link::start(
            target,
            device.clone(),
            server,
            request,
            executor,
        ))
    }

    /// What `device` says it can do, where it says, as another Plays does.
    pub fn capabilities(cx: &App, device: &Device) -> Option<Capabilities> {
        Self::target(cx, device).ok()?.capabilities(device)
    }

    /// The target `device` was found by, while it's looking.
    /// Trust whatever certificate `device` shows next, as the user said
    /// to once its connection failed as `Error::Changed`.
    pub fn trust(cx: &App, device: &Device) -> Result<(), String> {
        Self::target(cx, device)?.trust(device);
        Ok(())
    }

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
        let source = match source {
            stream_server::Source::File(path) => media::source::Source::File(path.clone()),
            stream_server::Source::Stream { url, .. } => media::source::Source::Url(url.clone()),
        };
        let place = place.map(|place| media::decoder::Place {
            picture: place.picture,
            sound: place.sound,
        });
        let opened = open_again(&source, place, &downloads, move || stopped());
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
