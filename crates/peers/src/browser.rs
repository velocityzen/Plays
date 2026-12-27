//! Finds other copies of Plays that accept casts.
//!
//! The search uses mDNS with the service type [`SERVICE`]. The receiver of
//! this process is not in the results.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Mutex;

use network::events::Receiver;
use network::lock;
use network::mdns::{self, Protocol, Record};
use sha2::{Digest, Sha512};

use crate::capabilities::Capabilities;
use crate::error::{Error, Result};
use crate::message::PROTOCOL;

/// The mDNS service type of a receiver.
pub const SERVICE: &str = "_plays._tcp.local.";

/// The longest version a Plays is shown by, in characters.
const MAX_VERSION: usize = 32;

/// A change in the list of receivers.
pub type Found = network::Found<Peer>;

/// A receiver on the network.
#[derive(Clone, PartialEq, Debug)]
pub struct Peer {
    /// The id of the receiver. It stays the same when the name or the address
    /// changes. See [`id_of`].
    pub id: String,
    /// The name of the receiver, as text for the user.
    pub name: String,
    /// The addresses of the receiver, in the order to try them.
    pub addresses: Vec<SocketAddr>,
    /// The version of Plays.
    pub version: String,
    /// The version of the protocol. Compare it with
    /// [`PROTOCOL`], because it can be older or newer.
    pub protocol: u32,
    /// The media that the receiver can play well.
    pub capabilities: Capabilities,
}

impl Peer {
    /// Reads a receiver from its mDNS record.
    ///
    /// Returns `None` if the record has no id, no address or no valid protocol
    /// version.
    pub fn from_record(record: &Record) -> Option<Self> {
        let id = record.txt("id").filter(|id| is_id(id))?;
        let addresses = record.socket_addresses();
        if addresses.is_empty() {
            return None;
        }
        let protocol = match record.txt("pv") {
            // The first adverts may not say.
            None => 1,
            Some(pv) => pv.trim().parse().ok().filter(|&pv| pv >= 1)?,
        };
        let version = network::shown_name(record.txt("v").unwrap_or_default());
        Some(Self {
            id: id.to_owned(),
            name: network::shown_name(&record.instance),
            addresses,
            version: version.chars().take(MAX_VERSION).collect(),
            protocol,
            capabilities: Capabilities::from_txt(|key| record.txt(key)),
        })
    }
}

/// Returns the id for a public key, which is the first 8 bytes of its SHA-512
/// hash in hexadecimal.
pub fn id_of(public: &[u8; 32]) -> String {
    pairing::hex::hex(&Sha512::digest(public)[..8])
}

/// Whether `id` is one `id_of` gives.
fn is_id(id: &str) -> bool {
    id.len() == 16
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Returns the TXT properties that announce a receiver.
///
/// They contain the `id`, the protocol version (`pv`), the `version` of Plays
/// (`v`) and the `capabilities`.
pub fn advert(id: &str, version: &str, capabilities: &Capabilities) -> Vec<(String, String)> {
    let mut txt = vec![
        ("id".to_owned(), id.to_owned()),
        ("pv".to_owned(), PROTOCOL.to_string()),
        ("v".to_owned(), version.to_owned()),
    ];
    txt.extend(
        capabilities
            .txt()
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value)),
    );
    txt
}

/// The ids of the receivers this Plays runs, each with how many: their
/// adverts are its own.
static OWN: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());

/// Take `id` as this Plays's own while a receiver of it runs.
pub(crate) fn own(id: &str) {
    *lock(&OWN).entry(id.to_owned()).or_default() += 1;
}

/// Its receiver stopped.
pub(crate) fn disown(id: &str) {
    let mut own = lock(&OWN);
    if let Some(count) = own.get_mut(id) {
        *count -= 1;
        if *count == 0 {
            own.remove(id);
        }
    }
}

fn is_own(id: &str) -> bool {
    lock(&OWN).contains_key(id)
}

/// Receiving Plays, as their adverts make them.
struct Plays;

impl Protocol for Plays {
    type Device = Peer;

    const NAME: &'static str = "plays";
    const SERVICES: &'static [&'static str] = &[SERVICE];

    fn id(_: usize, record: &Record) -> Option<String> {
        record.txt("id").filter(|id| is_id(id)).map(str::to_owned)
    }

    fn device(records: &[Option<&Record>]) -> Option<Peer> {
        let peer = Peer::from_record(records.first().copied().flatten()?)?;
        // This Plays itself: what's cast to it plays here again.
        (!is_own(&peer.id)).then_some(peer)
    }

    fn claiming(mut peer: Peer, id: &str) -> Peer {
        id.clone_into(&mut peer.id);
        peer
    }
}

/// Finds receivers in the background.
///
/// The search stops when the browser is dropped.
pub struct Browser(mdns::Browser<Plays>);

impl Browser {
    /// Starts to search. The returned channel gets a message for each change.
    ///
    /// # Errors
    ///
    /// Returns an error if mDNS or a thread cannot start.
    pub fn start() -> Result<(Self, Receiver<Found>)> {
        let (browser, found) = mdns::Browser::start().map_err(|err| match err {
            mdns::Error::Mdns(err) => Error::protocol(err.to_string()),
            mdns::Error::Io(err) => Error::Io(err),
        })?;
        Ok((Self(browser), found))
    }

    /// Returns the receivers that are known now.
    pub fn devices(&self) -> Vec<Peer> {
        self.0.devices()
    }
}

#[cfg(test)]
#[path = "tests/browser.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/browser_properties.rs"]
mod properties;
