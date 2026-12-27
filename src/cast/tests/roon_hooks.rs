//! A test's helpers for casting to Roon: a target that looks for a fake
//! server alone, and has found it.

use std::net::SocketAddr;
use std::sync::Arc;

use ::roon::{Browser, Clock};
use futures::{StreamExt as _, stream};

use super::RoonTarget;
use crate::cast::RoonServers;

impl RoonTarget {
    /// Look for the fake server that answers at `search`, back once it's
    /// found, let in as `servers` keep.
    pub fn start_at(search: SocketAddr, servers: Arc<RoonServers>, clock: Clock) -> Self {
        let looking = Browser::start_at(search, clock.clone());
        let (browser, mut found) = looking.expect("looking for the fake server");
        let first = network::events::wait(&mut found);
        let found = stream::iter(first).chain(found);
        Self::with(browser, found, servers, clock)
    }

    /// Back once it has heard all that the servers it's enabled in said.
    pub fn catch_up(&self) {
        for client in self.clients.known() {
            // They answer in turn.
            let _ = client.start_session("no such zone");
        }
    }
}
