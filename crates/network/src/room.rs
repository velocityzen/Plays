//! Limits how many found devices are stored.
//!
//! A device can send a new announcement again and again. These limits protect
//! the memory, and still leave room for a device that is switched on later.

use std::collections::HashMap;
use std::net::IpAddr;

/// The number of devices that are stored. After that, a new device replaces
/// the one that was silent for the longest time.
pub const MAX_KEPT: usize = 256;
/// The number of devices that are stored for one address. More devices at that
/// address are ignored.
///
/// This stops one computer that announces many ids from taking all the room. A
/// computer with many IPv6 addresses can still do this for some time, until
/// its older entries are replaced.
pub const MAX_PER_ADDRESS: usize = 16;

/// A stored device, or a part of one.
pub trait Heard {
    /// When it was last heard from.
    type Last: Ord;

    /// Returns when the device was last heard.
    fn last(&self) -> Self::Last;
    /// Returns `true` if the device has the address `ip`.
    fn is_at(&self, ip: IpAddr) -> bool;
}

/// The answer to whether a new device can be stored.
#[derive(Debug, PartialEq, Eq)]
pub enum Room {
    /// There is room.
    Free,
    /// There is room after you remove the device with this name.
    Of(String),
    /// There is no room, because this address has too many devices.
    None(IpAddr),
}

/// Decides whether there is room in `kept` for a new device with these
/// `addresses`.
pub fn room<T: Heard>(kept: &HashMap<String, T>, addresses: &[IpAddr]) -> Room {
    let at = |ip: IpAddr| kept.values().filter(|kept| kept.is_at(ip)).count();
    if let Some(&ip) = addresses.iter().find(|&&ip| at(ip) >= MAX_PER_ADDRESS) {
        return Room::None(ip);
    }
    if kept.len() < MAX_KEPT {
        return Room::Free;
    }
    let oldest = kept.iter().min_by_key(|(_, kept)| kept.last());
    oldest.map_or(Room::Free, |(name, _)| Room::Of(name.clone()))
}

#[cfg(test)]
#[path = "tests/room.rs"]
mod tests;
