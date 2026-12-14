//! Research prototype (MM-1479): the app's pool of hardware decoders
//! (`decoders::pool`), doing as `PLAYS_DECODER_POOL` says.

use std::sync::LazyLock;

use decoders::pool::{Admission, Policy, Pool};

static GLOBAL: LazyLock<Pool> = LazyLock::new(|| Pool::new(from_env()));

/// The app's pool.
pub fn global() -> &'static Pool {
    &GLOBAL
}

/// As `PLAYS_DECODER_POOL` names it: `none`, every decoder opened for its
/// task and closed by it, the default; `apart`, closing apart; `pooled`;
/// `pooled-cap1`, `pooled-cap2` or `pooled-adaptive`, pooled and
/// admitting the background so.
fn from_env() -> Policy {
    let named = std::env::var("PLAYS_DECODER_POOL").unwrap_or_default();
    match named.as_str() {
        "apart" => Policy::CLOSE_APART,
        "pooled" => Policy::POOLED,
        "pooled-cap1" => Policy {
            admission: Admission::Cap(1),
            ..Policy::POOLED
        },
        "pooled-cap2" => Policy {
            admission: Admission::Cap(2),
            ..Policy::POOLED
        },
        "pooled-adaptive" => Policy {
            admission: Admission::Adaptive,
            ..Policy::POOLED
        },
        _ => Policy::NONE,
    }
}
