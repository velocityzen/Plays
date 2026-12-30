//! SOOD, the protocol that finds Roon Servers.
//!
//! A query goes to a multicast group and to the broadcast address of each
//! network, and servers answer it. Each message is one datagram: the text
//! `SOOD`, a version, the letter `Q` or `R`, then a list of properties. A
//! property is a name with a length of one byte, then a value with a length of
//! two bytes.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};

use network::Identified;

/// SOOD's port, and its group.
pub(crate) const GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 90, 90), 9003);

/// What a server's API is known by, among what answers queries.
const SERVICE: &str = "00720724-5143-4a9b-abac-0e50cba674bb";

const MAGIC: &[u8] = b"SOOD";
const VERSION: u8 = 2;
/// The length of a value there isn't one of.
const NONE: u16 = u16::MAX;

/// A Roon Server on the network.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Server {
    /// The id of the server. It stays the same when the name or the address
    /// changes.
    pub id: String,
    /// The name that the user gave the server.
    pub name: String,
    /// The version of Roon, as text for the user.
    pub version: String,
    /// The address where the server accepts extensions.
    pub address: SocketAddr,
}

impl Identified for Server {
    fn id(&self) -> &str {
        &self.id
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Query,
    Reply,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Message {
    pub(crate) kind: Kind,
    /// In order, each by its name: `None` where it says it has no value.
    pub(crate) properties: Vec<(String, Option<String>)>,
}

impl Message {
    /// A query for servers, told apart from others by `transaction`.
    pub(crate) fn query(transaction: &str) -> Self {
        Self {
            kind: Kind::Query,
            properties: vec![
                ("query_service_id".into(), Some(SERVICE.into())),
                ("_tid".into(), Some(transaction.into())),
            ],
        }
    }

    /// Whether it's a query that servers answer.
    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn asks_for_servers(&self) -> bool {
        self.kind == Kind::Query && self.get("query_service_id") == Some(SERVICE)
    }

    /// `server`'s answer to a query.
    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn reply(server: &Server) -> Self {
        let property = |name: &str, value: &str| (name.to_owned(), Some(value.to_owned()));
        Self {
            kind: Kind::Reply,
            properties: vec![
                property("service_id", SERVICE),
                property("unique_id", &server.id),
                property("name", &server.name),
                property("display_version", &server.version),
                property("http_port", &server.address.port().to_string()),
            ],
        }
    }

    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        self.properties
            .iter()
            .find(|(key, _)| key == name)
            .and_then(|(_, value)| value.as_deref())
    }

    pub(crate) fn parse(datagram: &[u8]) -> Option<Self> {
        let rest = datagram.strip_prefix(MAGIC)?;
        let (&[VERSION, kind], mut rest) = rest.split_first_chunk()? else {
            return None;
        };
        let kind = match kind {
            b'Q' => Kind::Query,
            b'R' => Kind::Reply,
            _ => return None,
        };
        let mut properties = Vec::new();
        while let Some((&length, after)) = rest.split_first() {
            let (name, after) = after.split_at_checked(length.into())?;
            let (length, after) = after.split_first_chunk()?;
            let length = u16::from_be_bytes(*length);
            let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).ok();
            let name = text(name).filter(|name| !name.is_empty())?;
            if length == NONE {
                properties.push((name, None));
                rest = after;
                continue;
            }
            let (value, after) = after.split_at_checked(length.into())?;
            properties.push((name, Some(text(value)?)));
            rest = after;
        }
        Some(Self { kind, properties })
    }

    /// As it's sent. A name or a value too long for its length isn't.
    pub(crate) fn bytes(&self) -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        bytes.push(VERSION);
        bytes.push(match self.kind {
            Kind::Query => b'Q',
            Kind::Reply => b'R',
        });
        for (name, value) in &self.properties {
            let (Ok(named), Ok(valued)) = (
                u8::try_from(name.len()),
                u16::try_from(value.as_ref().map_or(NONE.into(), String::len)),
            ) else {
                continue;
            };
            if value.is_some() && valued == NONE {
                continue;
            }
            bytes.push(named);
            bytes.extend(name.as_bytes());
            bytes.extend(valued.to_be_bytes());
            bytes.extend(value.as_deref().unwrap_or_default().as_bytes());
        }
        bytes
    }
}

impl Server {
    /// The server that sent `message` from `from`: it's reached there, not
    /// where it may say it is, as anyone on the network can say anything.
    pub(crate) fn answering(message: &Message, from: IpAddr) -> Option<Self> {
        if message.kind != Kind::Reply || message.get("service_id") != Some(SERVICE) {
            return None;
        }
        let id = message.get("unique_id").filter(|id| !id.is_empty())?;
        let port = message.get("http_port")?.parse().ok()?;
        let name = network::shown_name(message.get("name").unwrap_or_default());
        Some(Self {
            id: id.to_owned(),
            name: if name.is_empty() {
                "Roon Server".to_owned()
            } else {
                name
            },
            version: network::shown_name(message.get("display_version").unwrap_or_default()),
            address: SocketAddr::new(from, port),
        })
    }
}

#[cfg(test)]
#[path = "tests/sood_fuzz.rs"]
mod fuzz;
#[cfg(test)]
#[path = "tests/sood_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/sood.rs"]
mod tests;
