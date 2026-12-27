//! Prevents sleep during playback.
//!
//! The screen stays on while a video plays. The computer stays awake, but the
//! screen can turn off, while only sound plays. When nothing plays, the normal
//! sleep settings of the system apply.

use std::time::Duration;

use gpui::App;

use crate::player_window::PlayerWindowHandle;

/// How often what plays is looked at.
const POLL: Duration = Duration::from_secs(1);
/// The most looks between tries to keep awake what couldn't be, as the
/// tries that failed in a row double them: about a minute.
const MAX_LOOKS_BETWEEN_TRIES: u32 = 63;

/// What must stay awake, in ascending order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Awake {
    #[default]
    Nothing,
    /// The computer, but not the screen. Only sound plays.
    Computer,
    /// The screen, and therefore the computer. A video plays.
    Screen,
}

/// Starts a task that checks every second what plays, and keeps the screen or
/// the computer awake as needed.
pub fn watch(cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut keeping = Keeping::default();
        let mut hold = None;
        loop {
            cx.background_executor().timer(POLL).await;
            let Ok(want) = cx.update(|cx| playing(cx)) else {
                return;
            };
            if !keeping.tries(want) {
                continue;
            }
            log::debug!("keeping awake: {want:?}");
            if let Some(old) = hold.take() {
                platform::release(old).await;
            }
            if want != Awake::Nothing {
                hold = platform::hold(want).await;
            }
            keeping.held(want, hold.is_some());
        }
    })
    .detach();
}

/// What's kept awake, and when to try again to keep awake what couldn't
/// be: the portal not up yet, say.
#[derive(Debug, Default)]
struct Keeping {
    awake: Awake,
    /// Tries in a row that failed.
    failed: u32,
    /// Looks to wait till the next.
    waits: u32,
}

impl Keeping {
    /// Whether to keep `want` awake now, in place of what is.
    fn tries(&mut self, want: Awake) -> bool {
        if want == self.awake {
            self.failed = 0;
            self.waits = 0;
            return false;
        }
        if self.waits > 0 {
            self.waits -= 1;
            return false;
        }
        true
    }

    /// That keeping `want` awake `held`, or not: nothing is, then.
    fn held(&mut self, want: Awake, held: bool) {
        if held || want == Awake::Nothing {
            self.awake = want;
            self.failed = 0;
            return;
        }
        log::warn!("can't keep awake {want:?}");
        self.awake = Awake::Nothing;
        self.failed += 1;
        self.waits = 2_u32
            .saturating_pow(self.failed)
            .saturating_sub(1)
            .min(MAX_LOOKS_BETWEEN_TRIES);
    }
}

/// Returns what must stay awake for the players in all windows.
pub fn playing(cx: &App) -> Awake {
    cx.windows()
        .into_iter()
        .filter_map(PlayerWindowHandle::of)
        .filter_map(|window| window.read(cx).ok().map(|w| w.keeps_awake(cx)))
        .max()
        .unwrap_or_default()
}

/// Power assertions, which the system drops itself when the app quits.
#[cfg(target_os = "macos")]
#[path = "awake+macos.rs"]
mod platform;

/// The desktop portal's inhibitors, which it drops itself when the app
/// quits.
#[cfg(target_os = "linux")]
#[path = "awake+linux.rs"]
mod platform;

#[cfg(test)]
#[path = "tests/awake.rs"]
mod tests;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod platform {
    use super::Awake;

    /// A request to stay awake. This system does not support it.
    pub struct Hold;

    /// Always returns `None`, because this system does not support the
    /// request.
    pub async fn hold(_awake: Awake) -> Option<Hold> {
        None
    }

    /// Does nothing.
    pub async fn release(_hold: Hold) {}
}
