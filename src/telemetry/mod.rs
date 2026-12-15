//! The telemetry window: the whole app's state at once, read again twice
//! a second, for working on Plays. Debug builds only. Ctrl-` opens and
//! closes it (`app.telemetry.toggle`).
//!
//! What it reads is plain (`telemetry`, the facts read at once, and
//! `process`, the memory, CPU and threads); each number kept for its
//! graph keeps its peak and last minute (`history`); `TelemetryView`
//! draws it, a graph beside each of those numbers (`graph_view`).
//! `app.caches.clear` empties the frame caches and the decoder pool
//! (`caches`), to see what they hold come back.

mod caches;
mod graph_view;
mod history;
mod process;
#[allow(clippy::module_inception)]
mod telemetry;
mod telemetry_view;

pub use caches::clear as clear_caches;
pub use telemetry_view::{is_open, turn_window};

/// When Plays started, as `started` marked it.
static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// Mark now as when Plays started, for the window to tell how long it
/// has run.
pub fn started() {
    STARTED.get_or_init(std::time::Instant::now);
}
