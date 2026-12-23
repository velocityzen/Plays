//! How many devices found are kept: adverts sent without end neither fill
//! this computer's memory, nor keep out a device switched on later.

use std::collections::HashMap;
use std::net::IpAddr;

/// The most kept: past it, the one heard from longest ago makes room for a
/// new one.
pub const MOST_KEPT: usize = 256;
/// The most kept at any one address: past it, others there are let be, so
/// one host giving many ids can't fill the room others need. A host with
/// many IPv6 addresses still can, for a while, till those heard from
/// longest ago make room.
pub const MOST_AT_ONE: usize = 16;

/// What's kept of a device found, or of a part of it.
pub trait Heard {
    /// When it was last heard from.
    type Last: Ord;

    fn last(&self) -> Self::Last;
    fn is_at(&self, ip: IpAddr) -> bool;
}

/// Whether another is kept.
#[derive(Debug, PartialEq, Eq)]
pub enum Room {
    Free,
    /// Once the one of this name is gone.
    Of(String),
    /// Not another at this address.
    None(IpAddr),
}

/// The room among those `kept`, by name, for a new one at `addresses`.
pub fn room<T: Heard>(kept: &HashMap<String, T>, addresses: &[IpAddr]) -> Room {
    let at = |ip: IpAddr| kept.values().filter(|kept| kept.is_at(ip)).count();
    if let Some(&ip) = addresses.iter().find(|&&ip| at(ip) >= MOST_AT_ONE) {
        return Room::None(ip);
    }
    if kept.len() < MOST_KEPT {
        return Room::Free;
    }
    let oldest = kept.iter().min_by_key(|(_, kept)| kept.last());
    oldest.map_or(Room::Free, |(name, _)| Room::Of(name.clone()))
}

#[cfg(test)]
#[path = "tests/room.rs"]
mod tests;
