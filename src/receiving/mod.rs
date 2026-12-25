//! Being cast to by other Plays on the network (`peers`), while Settings
//! let them (`casting.receive`): this Plays listens, and advertises itself
//! by the name Settings give it, or this computer's (`advert`). A sender
//! it doesn't know pairs first with the PIN it shows (`PinView`); what it
//! paired with is kept (`Kept`). Its advert says what it can do
//! (`capabilities`), and says it again as its screens or its sound's
//! device change. What each sender casts plays in a window
//! of its own, which the sender drives (`ReceivedCast`). Turned off, it's
//! found no more and every sender's connection ends, while the windows
//! stay open.

mod advert;
mod capabilities;
mod kept;
mod pin_view;
mod received;

use std::collections::BTreeSet;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use futures::StreamExt;
use gpui::{App, AppContext, Global, Task, WindowHandle};
use network::mdns::{Advertised, Service};
use peers::{Capabilities, Codec, Identity, Incoming};

#[cfg(test)]
pub use advert::nowhere;
pub use advert::{Advertise, on_the_network};
pub use kept::Kept;
pub use pin_view::PinView;
pub use received::ReceivedCast;

use crate::audio::{AudioEngine, Route};
use crate::cast::computer;
use crate::screens;
use crate::settings::Settings;
use crate::settings::fields::fitted_name;

/// The version of Plays its advert says.
const VERSION: &str = env!("CARGO_PKG_VERSION");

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
    /// Receive as Settings say, from now on, keeping what pairing leaves
    /// in `kept`, advertised by `advertise`.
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
        let found = cx.background_spawn(async move {
            let decodes = asked.unwrap_or_else(capabilities::hardware_decodes);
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
        let senders = cx.global::<Self>().kept.senders();
        let at = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
        let (receiver, mut heard) = match peers::Receiver::start(identity, senders, at) {
            Ok(started) => started,
            Err(err) => {
                Self::failed_to_start(format!("it can't listen: {err}"), cx);
                return;
            }
        };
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

    /// Why it doesn't receive, though it's turned on.
    pub fn failed(cx: &App) -> Option<&str> {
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
            // Through `global_mut`, so what shows the senders shows them
            // again.
            Incoming::Paired { sender, name } => {
                cx.global_mut::<Self>().kept.keep(&sender, name.as_deref());
            }
            Incoming::Connected(connection) => {
                let kept = &cx.global_mut::<Self>().kept;
                kept.connected(&connection.sender, &connection.name);
                ReceivedCast::start(connection, cx);
            }
            Incoming::Forgot { sender } => {
                cx.global_mut::<Self>().kept.forget(&sender);
            }
        }
    }

    /// The senders paired with, by name: each one's id and name.
    pub fn senders(cx: &App) -> Vec<(String, String)> {
        cx.try_global::<Self>()
            .map_or_else(Vec::new, |receiving| receiving.kept.named())
    }

    /// Forget sender `id`, which pairs again with a PIN, and end its
    /// connection.
    pub fn forget_sender(id: &str, cx: &mut App) {
        let receiving = cx.global_mut::<Self>();
        receiving.kept.forget(id);
        if let State::On(on) = &receiving.state {
            on.receiver.forget(id);
        }
    }

    /// What its advert says it can do, while it receives.
    pub fn told(cx: &App) -> Option<Capabilities> {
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

    /// Turn down the pairing whose PIN shows.
    pub fn refuse_pairing(cx: &mut App) {
        if let State::On(on) = &cx.global::<Self>().state {
            on.receiver.refuse_pairing();
        }
    }

    /// Whether it's on, taking casts.
    pub(super) fn is_on(cx: &App) -> bool {
        let state = cx.try_global::<Self>().map(|receiving| &receiving.state);
        matches!(state, Some(State::On(_)))
    }

    /// The port it listens on, while it does.
    #[cfg(test)]
    pub fn port(cx: &App) -> Option<u16> {
        match &cx.try_global::<Self>()?.state {
            State::On(on) => Some(on.receiver.port()),
            _ => None,
        }
    }

    /// Its id, as its advert gives it, while it listens.
    #[cfg(test)]
    pub fn id(cx: &App) -> Option<String> {
        match &cx.try_global::<Self>()?.state {
            State::On(on) => Some(on.receiver.id().to_owned()),
            _ => None,
        }
    }

    /// Advertise by `advertise` from now on.
    #[cfg(test)]
    pub fn advertise_with(advertise: Advertise, cx: &mut App) {
        cx.global_mut::<Self>().advertise = advertise;
    }

    /// Keep what pairing leaves in `kept` from now on.
    #[cfg(test)]
    pub fn keep_in(kept: Kept, cx: &mut App) {
        cx.global_mut::<Self>().kept = Arc::new(kept);
    }

    /// What pairing left.
    #[cfg(test)]
    pub fn kept(cx: &App) -> Arc<Kept> {
        Arc::clone(&cx.global::<Self>().kept)
    }

    /// The ids of the senders kept.
    #[cfg(test)]
    pub fn paired(cx: &App) -> Vec<String> {
        let kept = &cx.global::<Self>().kept;
        kept.senders().into_iter().map(|sender| sender.id).collect()
    }

    /// The PIN window, while a sender pairs.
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
