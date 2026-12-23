//! What the casting crates share on the network, so a fix in one reaches
//! them all: connecting to the first of a device's addresses that takes
//! it, connections taken that close for the other end however they're let
//! go of (`Accepted`), as many at once as a server takes (`listening`),
//! reading HTTP and RTSP messages within bounds and in time, names as
//! they're shown, how many devices found are kept (`room`), what one
//! claiming another's id is kept as, events sent with a bound on those
//! waiting, the time as a test steps it, waiting on other threads, and,
//! with the `mdns` feature, finding devices over mDNS.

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

/// A change in what's found.
#[derive(Clone, PartialEq, Debug)]
pub enum Found<D> {
    Added(D),
    /// Its name, address, or what it says of itself changed.
    Changed(D),
    Removed(D),
}

/// A name a device gives, as it's shown: without control characters,
/// which can't be shown and, a NUL, can't name a thread, nor those that
/// turn text around (U+202A to U+202E, U+2066 to U+2069), which could
/// make it read as another's; and without space around it.
pub fn shown_name(name: &str) -> String {
    let turns = |c: char| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    name.chars()
        .filter(|&c| !c.is_control() && !turns(c))
        .collect::<String>()
        .trim()
        .to_owned()
}

/// What a device claiming `id` at `address` is kept as, where another
/// heard of first has it: anyone on the network can give any id, so one
/// doesn't take another's place, but is kept apart from it, till the first
/// is gone.
pub fn claimed(id: &str, address: IpAddr) -> String {
    format!("{id} at {address}")
}

/// Lock `mutex`, even if a thread panicked holding it: what it guards is
/// still whole, as nothing here leaves it halfway changed.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// How many of its `timeout`s `connect_first` tries addresses for in all.
const TRIED_FOR: u32 = 3;

/// Connect to the first of `addresses` that takes it within `timeout`, in
/// order: a device on more than one network has an address on each, and
/// not all reach it from here. Gives the address it was. It starts trying
/// none after `TRIED_FOR` timeouts in all, so however many addresses take
/// nothing, they hold it up for one timeout more than that at most; those
/// refusing at once take next to none of it.
pub fn connect_first(
    addresses: &[SocketAddr],
    timeout: Duration,
) -> io::Result<(TcpStream, SocketAddr)> {
    connect_first_by(
        addresses,
        timeout,
        &Clock::system(),
        TcpStream::connect_timeout,
    )
}

/// As `connect_first`, each address tried with `connect`, the time they
/// took read from `clock`: as a test has it, stepping the clock as long
/// as each would take.
pub fn connect_first_by<S>(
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

/// A connection a listener took. Dropped, it's shut down both ways, not
/// only closed here: on macOS a connection is taken, then kept from
/// processes started after, so one started between the two has it too,
/// and would keep it open, the other end waiting on it.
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
