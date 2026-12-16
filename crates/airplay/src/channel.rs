//! AirPlay's encrypted connections, sealed as pairing's channel has it,
//! with the keys AirPlay names.

pub use pairing::channel::{Keys, Sealed};

/// The control connection's keys: RTSP and HTTP to the receiver.
pub fn control(secret: &[u8]) -> Keys {
    Keys::control(secret)
}

/// The event connection's, which the receiver writes on: named from its
/// side, so ours are the other way round.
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
