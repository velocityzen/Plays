//! The reduced motion setting.
//!
//! Users can ask the system to reduce motion. Fades and other animations then
//! have no duration, so the user interface changes immediately. Call
//! [`follow_system`] when the app starts, and get the duration of each
//! animation from [`quick`] or [`duration`].

use std::time::Duration;

use futures::channel::mpsc;
use futures::{Stream, StreamExt as _};
use gpui::{App, Global};

use super::fade::Fades;
use super::theme::motion::QUICK;

/// Whether the system is set to reduce motion.
struct Reduced(bool);

impl Global for Reduced {}

/// Returns `true` if the user interface must change without animations.
///
/// The default is `false`, until [`set_reduced`] or [`follow_system`] changes
/// it.
pub fn reduced(cx: &App) -> bool {
    cx.try_global::<Reduced>()
        .is_some_and(|&Reduced(reduced)| reduced)
}

/// Returns the duration of a quick change: [`QUICK`], or zero if motion is
/// reduced.
pub fn quick(cx: &App) -> Duration {
    duration(QUICK, cx)
}

/// Returns the duration of an animation: `over`, or zero if motion is reduced.
pub fn duration(over: Duration, cx: &App) -> Duration {
    if reduced(cx) { Duration::ZERO } else { over }
}

/// Turns reduced motion on or off for the whole app, including the tooltips.
///
/// All windows are drawn again if this changes the setting.
pub fn set_reduced(reduce: bool, cx: &mut App) {
    if reduce != reduced(cx) {
        cx.set_global(Reduced(reduce));
        Fades::get(cx).fade_tooltips(cx);
        cx.refresh_windows();
    }
}

/// Follows the reduced motion setting of the system, now and after each
/// change.
///
/// Call it once when the app starts. Do not call it in tests, because their
/// result must not depend on the system.
pub fn follow_system(cx: &mut App) {
    let (told, changes) = mpsc::unbounded();
    os::watch(told, cx);
    follow(changes, cx);
}

/// Reduce motion as each of `changes` says.
fn follow(changes: impl Stream<Item = bool> + Unpin + 'static, cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut changes = changes;
        while let Some(reduced) = changes.next().await {
            if cx.update(|cx| set_reduced(reduced, cx)).is_err() {
                break;
            }
        }
    })
    .detach();
}

#[cfg(target_os = "macos")]
#[path = "motion+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "motion+linux.rs"]
mod os;

#[cfg(test)]
#[path = "tests/motion.rs"]
mod tests;
