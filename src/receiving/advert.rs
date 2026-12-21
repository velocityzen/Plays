//! This Plays advertised to others over mDNS while it receives: by the name
//! Settings give it, at the port it listens on, with its id and what it can
//! do in its TXT record. Tests advertise to a record of their own.

use std::rc::Rc;

use network::mdns::{Advert, AdvertError, Service};

/// An advert, till it's let go of, which withdraws it.
pub trait Advertised {
    /// Shown as `instance` from now on.
    fn rename(&mut self, instance: &str) -> Result<(), AdvertError>;

    /// Its TXT record `txt` from now on.
    fn set_txt(&mut self, txt: &[(&str, &str)]) -> Result<(), AdvertError>;
}

impl Advertised for Advert {
    fn rename(&mut self, instance: &str) -> Result<(), AdvertError> {
        Advert::rename(self, instance)
    }

    fn set_txt(&mut self, txt: &[(&str, &str)]) -> Result<(), AdvertError> {
        Advert::set_txt(self, txt)
    }
}

/// Advertise a service, its addresses going by a host name.
pub type Advertise = Rc<dyn Fn(&str, Service) -> Result<Box<dyn Advertised>, AdvertError>>;

/// Advertised on the network, as Plays is.
pub fn on_the_network() -> Advertise {
    Rc::new(|host, service| Ok(Box::new(Advert::start(host, service)?)))
}

/// Advertised nowhere, as in tests: it does as if it was.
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

/// The name this Plays' addresses go by, its own, from its id: as
/// `plays-3f2a1b0c.local.`.
pub fn host(id: &str) -> String {
    format!("plays-{}.local.", id.get(..8).unwrap_or(id))
}
