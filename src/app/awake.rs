//! Keeping the screen awake while a video plays, and the computer while only
//! sound does. Once nothing plays, the system sleeps as it would.

use std::time::Duration;

use gpui::App;

use crate::ui::workspace::Workspace;

/// How often what plays is looked at.
const POLL: Duration = Duration::from_secs(1);

/// What playing keeps awake.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Awake {
    #[default]
    Nothing,
    /// The computer, but the screen may sleep: only sound plays.
    Computer,
    /// The screen, and so the computer: a video plays.
    Screen,
}

/// Look at what plays in every window, and keep awake what it needs.
pub fn watch(cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut awake = Awake::Nothing;
        let mut hold = None;
        loop {
            cx.background_executor().timer(POLL).await;
            let Ok(want) = cx.update(playing) else {
                return;
            };
            if want == awake {
                continue;
            }
            log::debug!("keeping awake: {want:?}");
            if let Some(old) = hold.take() {
                platform::release(old).await;
            }
            awake = want;
            if want != Awake::Nothing {
                hold = platform::hold(want).await;
            }
        }
    })
    .detach();
}

/// What the players in every window keep awake.
fn playing(cx: &mut App) -> Awake {
    cx.windows()
        .into_iter()
        .filter_map(|window| window.downcast::<Workspace>())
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

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod platform {
    use super::Awake;

    pub struct Hold;

    pub async fn hold(_awake: Awake) -> Option<Hold> {
        None
    }

    pub async fn release(_hold: Hold) {}
}
