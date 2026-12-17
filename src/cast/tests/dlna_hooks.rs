//! A test's helpers for DLNA casting: a target that looks for a fake
//! renderer alone.

use std::net::SocketAddr;

use ::dlna::Browser;

use super::DlnaTarget;

impl DlnaTarget {
    /// Look for the fake renderer that answers at `search`.
    pub fn start_at(search: SocketAddr) -> Self {
        let (browser, found) = Browser::start_at(search).expect("looking for the fake renderer");
        Self::with(browser, found)
    }
}
