//! The keys of the encrypted AirPlay connections. The encryption itself is in
//! the `pairing` crate.

pub use pairing::channel::{Keys, Sealed};

/// Returns the keys of the control connection, which carries RTSP and HTTP
/// requests to the receiver.
pub fn control(secret: &[u8]) -> Keys {
    Keys::control(secret)
}

/// Returns the keys of the event connection, on which the receiver sends
/// requests.
///
/// AirPlay names these keys from the point of view of the receiver, so the
/// read key and the write key are exchanged.
pub fn events(secret: &[u8]) -> Keys {
    Keys::derive(
        secret,
        "Events-Salt",
        "Events-Read-Encryption-Key",
        "Events-Write-Encryption-Key",
    )
}

#[cfg(test)]
#[path = "tests/channel.rs"]
mod tests;
