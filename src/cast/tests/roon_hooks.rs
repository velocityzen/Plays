//! A test's helpers for casting to Roon: a target that looks for a fake
//! server alone, and has found it.

use std::net::SocketAddr;
use std::sync::Arc;

use ::roon::{Browser, Clock};

use super::{Bell, Clients, Connected, RoonTarget};
use crate::cast::RoonServers;

impl RoonTarget {
    /// Look for the fake server that answers at `search`, back once it's
    /// found, let in as `servers` keep.
    pub fn start_at(search: SocketAddr, servers: Arc<RoonServers>, clock: Clock) -> Self {
        Self::ringing_at(search, servers, clock, Bell::new().0)
    }

    /// As `start_at`, ringing `bell`.
    pub(in crate::cast) fn ringing_at(
        search: SocketAddr,
        servers: Arc<RoonServers>,
        clock: Clock,
        bell: Bell,
    ) -> Self {
        let looking = Browser::start_at(search, clock.clone());
        let (browser, mut found) = looking.expect("looking for the fake server");
        let clients = Clients::new(servers, clock, bell);
        clients.take(network::events::wait(&mut found).expect("found"));
        Self::with(browser, found, clients).expect("a thread to connect on")
    }

    /// Back once its sessions were passed all that the servers it's enabled
    /// in said.
    pub fn catch_up(&self) {
        for connected in self.clients.known() {
            // They answer in turn.
            let _ = connected.client.start_session("no such zone");
        }
    }

    /// Whether a server let it in, and it knows its zones.
    pub fn is_let_in(&self) -> bool {
        self.clients.known().iter().any(Connected::is_enabled)
    }
}
