//! A video player timed by what its window shows, as a person sees it: real
//! input posted to it, its window captured as the screen shows it, and
//! each picture matched to the frame of the clip it is. How long a click
//! on the seek bar takes to show the frame it lands on, how closely the
//! picture follows a drag, how often it moves while a key is held, how many
//! frames due it shows playing at each speed and at what cost, and what it
//! holds in memory.
//!
//! What a player is, where its seek bar lies and which keys it takes are
//! told; nothing here knows one player from another. Running a player is
//! macOS only: ScreenCaptureKit captures, and Accessibility places its
//! window and lets input be posted.

pub mod matching;
pub mod metrics;
pub mod plan;
pub mod reference;
pub mod report;
pub mod stats;
pub mod thumb;

#[cfg(target_os = "macos")]
#[path = "capture+macos.rs"]
pub mod capture;
#[cfg(target_os = "macos")]
#[path = "input+macos.rs"]
pub mod input;
#[cfg(target_os = "macos")]
#[path = "player+macos.rs"]
pub mod player;
#[cfg(target_os = "macos")]
#[path = "run+macos.rs"]
pub mod run;
#[cfg(target_os = "macos")]
#[path = "usage+macos.rs"]
pub mod usage;
