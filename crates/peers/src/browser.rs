//! Finding other Plays that receive: mDNS for `_plays._tcp`, each by the
//! id its advert gives. This Plays's own advert is left out.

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

/// The service a receiving Plays advertises.
pub const SERVICE: &str = "_plays._tcp.local.";

/// The longest version a Plays is shown by, in characters.
const MOST_VERSION: usize = 32;

/// A change in what's found: a Plays added, its name, address or what it
/// says it does changed, or gone.
pub type Found = network::Found<Peer>;

/// A receiving Plays found on the network.
#[derive(Clone, PartialEq, Debug)]
pub struct Peer {
    /// Its id, which stays as its name and address change: `id_of` its
    /// key.
    pub id: String,
    pub name: String,
    /// Where it takes senders, in the order to try.
    pub addresses: Vec<SocketAddr>,
    /// The version of Plays it is.
    pub version: String,
    /// The version of the protocol it speaks: `PROTOCOL`, or an older or
    /// a newer one.
    pub protocol: u32,
    pub capabilities: Capabilities,
}

impl Peer {
    /// As its advert describes it: `None` without an id, an address or a
    /// protocol version that can be read.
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
            version: version.chars().take(MOST_VERSION).collect(),
            protocol,
            capabilities: Capabilities::from_txt(|key| record.txt(key)),
        })
    }
}

/// The id a receiving Plays is known by: the first 8 bytes of the SHA-512
/// of its public key, in hex.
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

/// The TXT record a receiving Plays advertises: its `id`, the protocol
/// version (`pv`), its version of Plays (`v`), and its capabilities.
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

/// Finds receiving Plays in the background, as they come and go.
pub struct Browser(mdns::Browser<Plays>);

impl Browser {
    /// Start looking; what's found comes over the channel too.
    pub fn start() -> Result<(Self, Receiver<Found>)> {
        let (browser, found) = mdns::Browser::start().map_err(|err| match err {
            mdns::Error::Mdns(err) => Error::protocol(err.to_string()),
            mdns::Error::Io(err) => Error::Io(err),
        })?;
        Ok((Self(browser), found))
    }

    /// The Plays found so far.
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
