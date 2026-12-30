//! A test's helpers for casting: targets set up already, on this
//! computer alone.

use std::net::SocketAddr;
use std::sync::Arc;

use super::{Casting, Kept, Looker, Spawner, Target};

impl Casting {
    /// These targets, looking already, each a protocol of its
    /// own which starts it again when turned on; serving this computer
    /// only, where fake devices are, so no firewall asks about it. They
    /// stop looking, and pair, on the caller's thread.
    pub fn local(targets: Vec<Arc<dyn Target>>) -> Self {
        let kept = targets
            .into_iter()
            .map(|target| {
                let again = Arc::clone(&target);
                Kept {
                    looker: Looker::new(target.kind(), move |_| Ok(Arc::clone(&again))),
                    target: Some(Ok(target)),
                }
            })
            .collect();
        Self {
            spawner: Spawner::Here,
            ..Self::serving_on(kept, SocketAddr::from(([127, 0, 0, 1], 0)))
        }
    }
}
