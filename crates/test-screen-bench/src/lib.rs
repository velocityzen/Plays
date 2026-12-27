//! Measures how smoothly a video player shows frames.
//!
//! The benchmark uses the player as a person does. It sends real mouse and key
//! events, captures the window from the screen, and matches each picture to a
//! frame of the clip. It measures these things:
//!
//! - the time from a click on the seek bar to the clicked frame
//! - how closely the picture follows a drag along the seek bar
//! - how often the picture changes while a key is held
//! - how many of the due frames the player shows at each speed, with the CPU
//!   time and the energy that this costs
//! - how much memory the player uses
//!
//! The crate knows no player in particular. The caller gives the program, the
//! position of its seek bar and its keys.
//!
//! To measure a player:
//!
//! 1. Check the permissions with `player::check_permissions`, and check that
//!    the screen is unlocked with `player::check_unlocked`.
//! 2. Load the frames of the clip with [`reference::load`], and make a
//!    [`matching::Matcher`] from them.
//! 3. Do a [`plan::Scenario`] with `run::once`. If the result is
//!    `Outcome::Redo`, do it again.
//! 4. Turn the recorded pictures and events into numbers with a function of
//!    [`metrics`], such as [`metrics::clicks`].
//! 5. Print the numbers of several runs with [`report::tables`].
//!
//! The modules `capture`, `input`, `player`, `run` and `usage` exist only on
//! macOS. They need the permissions for Accessibility, to send input and to
//! place the window, and for Screen Recording, to capture the window.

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
