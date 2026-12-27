//! The telemetry window, which shows the state of the whole app for the
//! development of Plays.
//!
//! It exists only in debug builds. Ctrl with the backtick key opens and closes
//! it (`app.telemetry.toggle`). It reads the state twice a second, and shows a
//! graph of the last minute for the most important numbers.
//!
//! - `telemetry` reads the state of the app and lists it as lines of text.
//! - `process` reads the memory, the CPU time and the threads of the process.
//! - `history` and `graph_view` keep the numbers and draw the graphs.
//! - `telemetry_view` is the window.
//! - `caches` empties the frame caches and the decoder pool
//!   (`app.caches.clear`), so that you can see how they fill again.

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

/// Sets the current time as the start of Plays. The window shows the time
/// since then.
pub fn started() {
    STARTED.get_or_init(std::time::Instant::now);
}
