//! The announcement of this Plays to other copies of Plays on the network,
//! over mDNS.
//!
//! mDNS finds services on a local network without a server. The announcement
//! has the name from Settings, the port, the id, and what this Plays can do.
//! It exists only while receiving is on. Tests use an announcement of their
//! own.

use std::rc::Rc;

use network::mdns::{Advert, AdvertError, Advertised, Service};

/// A function that announces a service. Its first argument is the host name
/// for the addresses.
pub type Advertise = Rc<dyn Fn(&str, Service) -> Result<Box<dyn Advertised>, AdvertError>>;

/// Returns a function that announces the service on the network. The app uses
/// this one.
pub fn on_the_network() -> Advertise {
    Rc::new(|host, service| Ok(Box::new(Advert::start(host, service)?)))
}

/// Returns a function that only pretends to announce the service, for tests.
#[cfg(test)]
pub fn nowhere() -> Advertise {
    struct Nowhere;
    impl Advertised for Nowhere {
        fn rename(&mut self, _: &str) -> Result<(), AdvertError> {
            Ok(())
        }

        fn set_txt(&mut self, _: &[(&str, &str)]) -> Result<(), AdvertError> {
            Ok(())
        }
    }
    Rc::new(|_, _| Ok(Box::new(Nowhere)))
}

/// Returns the host name of the Plays with this id, such as
/// `plays-3f2a1b0c.local.`.
pub fn host(id: &str) -> String {
    format!("plays-{}.local.", id.get(..8).unwrap_or(id))
}
