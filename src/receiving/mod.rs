//! Being cast to by other Plays on the network (`peers`), while Settings
//! let them (`casting.receive`): this Plays listens, and advertises itself
//! by the name Settings give it, or this computer's (`advert`). A sender
//! it doesn't know pairs first with the PIN it shows (`PinView`); what it
//! paired with is kept (`Kept`). What each sender casts plays in a window
//! of its own, which the sender drives (`ReceivedCast`). Turned off, it's
//! found no more and every sender's connection ends, while the windows
//! stay open.

mod advert;
mod kept;
mod pin_view;
mod received;

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use futures::StreamExt;
use gpui::{App, AppContext, Global, Task, WindowHandle};
use network::mdns::Service;
use peers::{Capabilities, Identity, Incoming};

#[cfg(test)]
pub use advert::nowhere;
pub use advert::{Advertise, Advertised, on_the_network};
pub use kept::Kept;
pub use pin_view::PinView;
pub use received::ReceivedCast;

use crate::cast::computer;
use crate::settings::Settings;

/// The version of Plays its advert says.
const VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct Receiving {
    kept: Arc<Kept>,
    advertise: Advertise,
    state: State,
    /// The PIN window, while a sender pairs.
    pin: Option<WindowHandle<PinView>>,
}

impl Global for Receiving {}

enum State {
    Off,
    /// Its key read off the UI thread, to start with.
    Starting {
        _reading: Task<()>,
    },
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
        });
        Self::follow_settings(cx);
        cx.observe_global::<Settings>(Self::follow_settings)
            .detach();
    }

    /// Start or stop as Settings now say, or go by another name.
    fn follow_settings(cx: &mut App) {
        let settings = &cx.global::<Settings>().casting;
        let (on, name) = (settings.receive, shown_name(&settings.receive_name));
        let receiving = cx.global_mut::<Self>();
        match (&mut receiving.state, on) {
            (State::Off, true) => Self::start(cx),
            (State::Starting { .. } | State::On(_), false) => Self::stop(cx),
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

    /// Read its key, off the UI thread, then listen and advertise.
    fn start(cx: &mut App) {
        let kept = Arc::clone(&cx.global::<Self>().kept);
        let identity = cx.background_spawn(async move { kept.identity() });
        let starting = cx.spawn(async move |cx| {
            let identity = identity.await;
            cx.update(|cx| Self::started(identity, cx)).ok();
        });
        cx.global_mut::<Self>().state = State::Starting { _reading: starting };
    }

    /// Listen as `identity`, and advertise it.
    fn started(identity: Identity, cx: &mut App) {
        let senders = cx.global::<Self>().kept.senders();
        let at = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
        let (receiver, mut heard) = match peers::Receiver::start(identity, senders, at) {
            Ok(started) => started,
            Err(err) => {
                log::error!("receiving: can't listen: {err}");
                cx.global_mut::<Self>().state = State::Off;
                return;
            }
        };
        let name = shown_name(&cx.global::<Settings>().casting.receive_name);
        let service = Service {
            kind: peers::SERVICE.to_owned(),
            instance: name.clone(),
            host: advert::host(receiver.id()),
            port: receiver.port(),
        };
        let txt = peers::advert(receiver.id(), VERSION, &Capabilities::default());
        let txt: Vec<(&str, &str)> = txt
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        let advert = (cx.global::<Self>().advertise)(service, &txt)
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
            _hearing: hearing,
        });
    }

    /// Be found no more, and end every sender's connection; the windows of
    /// what they cast stay open.
    fn stop(cx: &mut App) {
        cx.global_mut::<Self>().state = State::Off;
        Self::close_pin(cx);
    }

    fn hear(incoming: Incoming, cx: &mut App) {
        match incoming {
            Incoming::Pin(pin) => {
                Self::close_pin(cx);
                cx.global_mut::<Self>().pin = PinView::open_window(pin, cx);
            }
            Incoming::PinDone => Self::close_pin(cx),
            Incoming::Paired(sender) => cx.global::<Self>().kept.keep(&sender),
            Incoming::Connected(connection) => ReceivedCast::start(connection, cx),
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

/// What other Plays show this one as: `name` as Settings give it, else
/// this computer's.
fn shown_name(name: &str) -> String {
    match name.trim() {
        "" => computer::name(),
        name => name.to_owned(),
    }
}

#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;
