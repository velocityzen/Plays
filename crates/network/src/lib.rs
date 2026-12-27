//! Network code that the casting crates share.
//!
//! - [`connect_first`] connects to a device that has several addresses.
//! - [`listening`] accepts connections, with limits on how many are open.
//! - [`http`] reads HTTP and RTSP messages, with limits on their size and
//!   time.
//! - [`events`] sends events between threads, with a limit on how many wait.
//! - [`room`] limits how many found devices are stored.
//! - [`clock`] and [`sync`] let threads wait, and let tests control the time.
//! - `mdns` finds and announces devices. It needs the `mdns` feature.
//!
//! Devices on a network can send anything, by mistake or on purpose. For this
//! reason, everything in this crate that takes data from a device has a limit.

#![forbid(unsafe_code)]

pub mod clock;
pub mod events;
pub mod http;
pub mod listening;
#[cfg(feature = "mdns")]
pub mod mdns;
pub mod room;
pub mod sync;

use std::io;
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream};
use std::ops::{Deref, DerefMut};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use clock::Clock;

/// A change in the list of devices that were found.
#[derive(Clone, PartialEq, Debug)]
pub enum Found<D> {
    /// A device appeared.
    Added(D),
    /// The name, the address or the properties of a device changed.
    Changed(D),
    /// A device is gone.
    Removed(D),
}

/// Cleans a name that a device gave, so that it is safe to show.
///
/// This function removes control characters and the spaces around the name. It
/// also removes the characters that change the direction of text (U+202A to
/// U+202E and U+2066 to U+2069), because they can make one name look like
/// another.
pub fn shown_name(name: &str) -> String {
    let turns = |c: char| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    name.chars()
        .filter(|&c| !c.is_control() && !turns(c))
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Returns a separate name for a device that uses an `id` which another device
/// already has.
///
/// Any device can claim any id. The first device keeps the plain id, and the
/// second one is stored under this name until the first one is gone.
pub fn claimed(id: &str, address: IpAddr) -> String {
    format!("{id} at {address}")
}

/// Locks `mutex`, even if a thread panicked while it held the lock.
///
/// Use this function only for data that is valid at every moment, because the
/// thread can panic between two changes.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// How many of its `timeout`s `connect_first` tries addresses for in all.
const TRIED_FOR: u32 = 3;

/// Connects to the first address that accepts the connection, and returns that
/// address.
///
/// A device on several networks has an address on each, and not all of them
/// can be reached. This function tries the addresses in order, and waits up to
/// `timeout` for each. After three times the `timeout` in total, it does not
/// try any more addresses.
///
/// # Errors
///
/// Returns the error of the last attempt if no address accepts the connection.
/// Returns an error of the kind [`NotFound`](io::ErrorKind::NotFound) if
/// `addresses` is empty.
pub fn connect_first(
    addresses: &[SocketAddr],
    timeout: Duration,
) -> io::Result<(TcpStream, SocketAddr)> {
    connect_first_with_clock(
        addresses,
        timeout,
        &Clock::system(),
        TcpStream::connect_timeout,
    )
}

/// Does the same as [`connect_first`], with a custom `connect` function and
/// `clock`.
///
/// Tests use this function to control how long each attempt takes.
///
/// # Errors
///
/// Returns an error in the same cases as [`connect_first`].
pub fn connect_first_with_clock<S>(
    addresses: &[SocketAddr],
    timeout: Duration,
    clock: &Clock,
    mut connect: impl FnMut(&SocketAddr, Duration) -> io::Result<S>,
) -> io::Result<(S, SocketAddr)> {
    let until = clock.now() + timeout * TRIED_FOR;
    let mut refused = None;
    for &address in addresses {
        if clock.now() >= until {
            log::debug!("{address} and those after it not tried in time");
            break;
        }
        match connect(&address, timeout) {
            Ok(stream) => return Ok((stream, address)),
            Err(err) => {
                log::debug!("{address}: {err}");
                refused = Some(err);
            }
        }
    }
    Err(refused.unwrap_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no address")))
}

/// A connection that a listener accepted, which closes completely when it is
/// dropped.
///
/// On macOS, a process that starts at the wrong moment can inherit a new
/// connection. A normal close does not end such a connection, because the
/// other process still holds it. This type shuts the connection down in both
/// directions instead, so that the other end always sees it close.
#[derive(Debug)]
pub struct Accepted(TcpStream);

impl From<TcpStream> for Accepted {
    fn from(stream: TcpStream) -> Self {
        Self(stream)
    }
}

impl Deref for Accepted {
    type Target = TcpStream;

    fn deref(&self) -> &TcpStream {
        &self.0
    }
}

impl DerefMut for Accepted {
    fn deref_mut(&mut self) -> &mut TcpStream {
        &mut self.0
    }
}

impl Drop for Accepted {
    fn drop(&mut self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

#[cfg(test)]
#[path = "tests/network.rs"]
mod tests;
