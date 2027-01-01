//! Receiving, which lets other copies of Plays on the network cast to this one
//! (`peers`).
//!
//! Receiving is on while the setting `casting.receive` is on. This Plays then
//! listens for connections and announces itself (`advert`). The name is from
//! Settings, or else the name of this computer. The announcement also says
//! what this Plays can do (`capabilities`), and is updated when the screens or
//! the audio device change.
//!
//! A sender that is not known must first pair with the PIN that this Plays
//! shows ([`PinView`]). The paired senders are stored ([`Kept`]). The media of
//! each sender plays in a window of its own, which the sender controls
//! ([`ReceivedCast`]).
//!
//! When receiving is turned off, the announcement and all connections end. The
//! windows stay open.

mod advert;
mod capabilities;
mod kept;
mod pairing;
mod pin_view;
mod received;

use std::collections::BTreeSet;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Instant;

use futures::StreamExt;
use gpui::{App, AppContext, Global, Task, WindowHandle};
use network::mdns::{Advertised, Service};
use peers::{Capabilities, Codec, Identity, Incoming, Keeper, Senders};

#[cfg(test)]
pub use advert::nowhere;
pub use advert::{Advertise, on_the_network};
pub use kept::Kept;
pub use pin_view::PinView;
pub use received::ReceivedCast;

use self::pairing::Pairing;
use crate::audio::{AudioEngine, Route};
use crate::cast::{Casting, computer};
use crate::resources::Resources;
use crate::screens;
use crate::settings::Settings;
use crate::settings::fields::fitted_name;

/// The version of Plays its advert says.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The state of receiving, as a global of the app.
pub struct Receiving {
    kept: Arc<Kept>,
    advertise: Advertise,
    state: State,
    /// The PIN window, while a sender pairs.
    pin: Option<WindowHandle<PinView>>,
    /// The codecs its GPU decodes, once asked.
    decodes: Option<BTreeSet<Codec>>,
}

impl Global for Receiving {}

enum State {
    Off,
    /// Its key read off the UI thread, to start with.
    Starting {
        _reading: Task<()>,
    },
    /// Turned on, but not receiving: why. Turned off and on, it's tried
    /// again.
    Failed(String),
    On(On),
}

/// Receiving.
struct On {
    receiver: peers::Receiver,
    /// The sender that pairs with it, and those that tried.
    pairing: Arc<Pairing>,
    /// None where it couldn't be advertised: it's found by no one, though
    /// it listens.
    advert: Option<Box<dyn Advertised>>,
    /// What it's advertised as.
    name: String,
    /// What its advert says it can do.
    told: Capabilities,
    /// Hears what the receiver hears, till it's let go of.
    _hearing: Task<()>,
}

impl Receiving {
    /// Starts to follow the setting for receiving. Call it once when the app
    /// starts.
    ///
    /// `kept` stores the paired senders, and `advertise` announces this Plays.
    pub fn set_up(kept: Kept, advertise: Advertise, cx: &mut App) {
        cx.set_global(Self {
            kept: Arc::new(kept),
            advertise,
            state: State::Off,
            pin: None,
            decodes: None,
        });
        Self::follow_settings(cx);
        cx.observe_global::<Settings>(Self::follow_settings)
            .detach();
        screens::on_change(cx, Self::capabilities_changed).detach();
        cx.observe_global::<AudioEngine>(Self::capabilities_changed)
            .detach();
    }

    /// Start or stop as Settings now say, or go by another name.
    fn follow_settings(cx: &mut App) {
        let settings = &cx.global::<Settings>().casting;
        let name = shown_name(&settings.receive_name, &computer::name());
        let on = settings.receive;
        let receiving = cx.global_mut::<Self>();
        match (&mut receiving.state, on) {
            (State::Off, true) => Self::start(cx),
            (State::Starting { .. } | State::Failed(_) | State::On(_), false) => Self::stop(cx),
            (State::On(receiving), true) if receiving.name != name => {
                if let Some(advert) = &mut receiving.advert
                    && let Err(err) = advert.rename(&name)
                {
                    log::warn!("receiving: can't be called {name}: {err}");
                    return;
                }
                receiving.name = name;
            }
            _ => {}
        }
    }

    /// Read its key and ask what its GPU decodes, off the UI thread, then
    /// listen and advertise.
    fn start(cx: &mut App) {
        let receiving = cx.global::<Self>();
        let (kept, asked) = (Arc::clone(&receiving.kept), receiving.decodes.clone());
        let decoders = Resources::of(cx).media.decoders.clone();
        let found = cx.background_spawn(async move {
            let decodes =
                asked.unwrap_or_else(|| capabilities::hardware_decodes(decoders.devices()));
            (kept.identity(), decodes)
        });
        let starting = cx.spawn(async move |cx| {
            let (identity, decodes) = found.await;
            cx.update(|cx| match identity {
                Ok(identity) => Self::started(identity, decodes, cx),
                Err(why) => {
                    let why = format!("the keychain doesn't give this Plays' key: {why}");
                    Self::failed_to_start(why, cx);
                }
            })
            .ok();
        });
        cx.global_mut::<Self>().state = State::Starting { _reading: starting };
    }

    /// Listen as `identity`, and advertise it, its GPU decoding `decodes`.
    fn started(identity: Identity, decodes: BTreeSet<Codec>, cx: &mut App) {
        let told = capabilities::now(&decodes, cx);
        cx.global_mut::<Self>().decodes = Some(decodes);
        let senders = Arc::clone(&cx.global::<Self>().kept) as Arc<dyn Senders>;
        let at = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
        let pairing = Arc::new(Pairing::default());
        let started = peers::Receiver::start(identity, senders, Arc::clone(&pairing), at);
        let (receiver, mut heard) = match started {
            Ok(started) => started,
            Err(err) => {
                Self::failed_to_start(format!("it can't listen: {err}"), cx);
                return;
            }
        };
        Casting::leave_out(receiver.id(), cx);
        let name = shown_name(
            &cx.global::<Settings>().casting.receive_name,
            &computer::name(),
        );
        let service = Service {
            kind: peers::SERVICE.to_owned(),
            instance: name.clone(),
            port: receiver.port(),
            txt: peers::advert(receiver.id(), VERSION, &told),
        };
        log::info!("receiving: as {name}, saying it can do {told:?}");
        let host = advert::host(receiver.id());
        let advert = (cx.global::<Self>().advertise)(&host, service)
            .inspect_err(|err| log::error!("receiving: can't advertise it: {err}"))
            .ok();
        let hearing = cx.spawn(async move |cx| {
            while let Some(incoming) = heard.next().await {
                if cx.update(|cx| Self::hear(incoming, cx)).is_err() {
                    break;
                }
            }
        });
        cx.global_mut::<Self>().state = State::On(On {
            receiver,
            pairing,
            advert,
            name,
            told,
            _hearing: hearing,
        });
    }

    fn failed_to_start(why: String, cx: &mut App) {
        log::error!("receiving: {why}");
        cx.global_mut::<Self>().state = State::Failed(why);
    }

    /// Returns why receiving failed to start although it is turned on, or
    /// `None` if it did not fail.
    pub fn failure(cx: &App) -> Option<&str> {
        match &cx.try_global::<Self>()?.state {
            State::Failed(why) => Some(why),
            _ => None,
        }
    }

    /// Say again what it can do, where that changed: a screen came, went
    /// or changed, or its sound plays on another device, once that's open.
    fn capabilities_changed(cx: &mut App) {
        let Some(decodes) = &cx.global::<Self>().decodes else {
            return;
        };
        if let Some(Route::Opening(_)) = AudioEngine::route(cx) {
            return;
        }
        let now = capabilities::now(decodes, cx);
        let State::On(on) = &mut cx.global_mut::<Self>().state else {
            return;
        };
        if on.told == now {
            return;
        }
        let txt = peers::advert(on.receiver.id(), VERSION, &now);
        if let Some(advert) = &mut on.advert
            && let Err(err) = advert.set_txt(&pairs(&txt))
        {
            log::warn!("receiving: can't say what it can do: {err}");
            return;
        }
        log::info!("receiving: saying it can do {now:?}");
        on.told = now;
    }

    /// Be found no more, and end every sender's connection; the windows of
    /// what they cast stay open, and the subtitles fetched for them go.
    fn stop(cx: &mut App) {
        cx.global_mut::<Self>().state = State::Off;
        Self::close_pin(cx);
        received::delete_fetched(cx);
    }

    fn hear(incoming: Incoming, cx: &mut App) {
        match incoming {
            Incoming::Pin { pin, from } => {
                Self::close_pin(cx);
                cx.global_mut::<Self>().pin = PinView::open_window(pin, from, cx);
            }
            Incoming::PinDone => Self::close_pin(cx),
            // Kept by now: what shows the senders shows them again.
            Incoming::Paired { .. } | Incoming::Forgot { .. } => {
                cx.global_mut::<Self>();
            }
            Incoming::Connected(connection) => {
                let kept = &cx.global_mut::<Self>().kept;
                kept.set_sender_name(&connection.sender, &connection.name);
                ReceivedCast::start(connection, cx);
            }
        }
    }

    /// Returns the id and the name of each paired sender, sorted by name.
    pub fn senders(cx: &App) -> Vec<(String, String)> {
        cx.try_global::<Self>()
            .map_or_else(Vec::new, |receiving| receiving.kept.senders_by_name())
    }

    /// Removes the sender `id`, and ends its connection. The sender must then
    /// pair again with a PIN.
    pub fn forget_sender(id: &str, cx: &mut App) {
        let receiving = cx.global_mut::<Self>();
        match &receiving.state {
            State::On(on) => on.receiver.forget(id),
            _ => receiving.kept.forget(id),
        };
    }

    /// Returns what the announcement says that this Plays can do, or `None` if
    /// receiving is not on.
    pub fn advertised_capabilities(cx: &App) -> Option<Capabilities> {
        match &cx.try_global::<Self>()?.state {
            State::On(on) => Some(on.told.clone()),
            _ => None,
        }
    }

    fn close_pin(cx: &mut App) {
        if let Some(pin) = cx.global_mut::<Self>().pin.take() {
            pin.update(cx, |_, window, _| window.remove_window()).ok();
        }
    }

    /// Refuses the sender that wants to pair now, and whose PIN shows.
    pub fn refuse_pairing(cx: &mut App) {
        if let State::On(on) = &cx.global::<Self>().state {
            let refused = on.pairing.with(|core| core.refuse(Instant::now()));
            if let Some(connection) = refused {
                on.receiver.close(connection);
            }
        }
    }

    /// Whether it's on, taking casts.
    pub(super) fn is_on(cx: &App) -> bool {
        let state = cx.try_global::<Self>().map(|receiving| &receiving.state);
        matches!(state, Some(State::On(_)))
    }

    /// Returns the port that receiving listens on, or `None` if it is not on.
    #[cfg(test)]
    pub fn port(cx: &App) -> Option<u16> {
        match &cx.try_global::<Self>()?.state {
            State::On(on) => Some(on.receiver.port()),
            _ => None,
        }
    }

    /// Returns the id in the announcement, or `None` if receiving is not on.
    #[cfg(test)]
    pub fn id(cx: &App) -> Option<String> {
        match &cx.try_global::<Self>()?.state {
            State::On(on) => Some(on.receiver.id().to_owned()),
            _ => None,
        }
    }

    /// Uses `advertise` for the next announcement.
    #[cfg(test)]
    pub fn advertise_with(advertise: Advertise, cx: &mut App) {
        cx.global_mut::<Self>().advertise = advertise;
    }

    /// Uses `kept` to store the paired senders from now on.
    #[cfg(test)]
    pub fn keep_in(kept: Kept, cx: &mut App) {
        cx.global_mut::<Self>().kept = Arc::new(kept);
    }

    /// Returns the stored data.
    #[cfg(test)]
    pub fn kept(cx: &App) -> Arc<Kept> {
        Arc::clone(&cx.global::<Self>().kept)
    }

    /// Returns the ids of the paired senders.
    #[cfg(test)]
    pub fn paired(cx: &App) -> Vec<String> {
        let kept = &cx.global::<Self>().kept;
        kept.senders().into_iter().map(|sender| sender.id).collect()
    }

    /// Calls `look` with the state of the pairing. Returns `None` if receiving
    /// is not on.
    #[cfg(test)]
    pub fn look_at_pairing<T>(cx: &App, look: impl FnOnce(&peers::Core) -> T) -> Option<T> {
        match &cx.try_global::<Self>()?.state {
            State::On(on) => Some(on.pairing.with(|core| look(core))),
            _ => None,
        }
    }

    /// Returns the PIN window, or `None` if no sender is about to pair.
    #[cfg(test)]
    pub fn pin_window(cx: &App) -> Option<WindowHandle<PinView>> {
        cx.try_global::<Self>()?.pin
    }
}

/// `txt` as an advert takes it.
fn pairs(txt: &[(String, String)]) -> Vec<(&str, &str)> {
    txt.iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect()
}

/// What other Plays show this one as: `name` as Settings give it, else
/// this computer's, `computer`, each fitted as a name is; else "Plays".
fn shown_name(name: &str, computer: &str) -> String {
    [name, computer]
        .into_iter()
        .map(fitted_name)
        .find(|name| !name.is_empty())
        .unwrap_or_else(|| "Plays".to_owned())
}

#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;
