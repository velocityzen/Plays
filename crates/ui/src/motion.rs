//! Whether the UI moves as it changes. Where the system is set to reduce
//! motion, what else fades, rolls or flies changes at once.

use std::time::Duration;

use futures::channel::mpsc;
use futures::{Stream, StreamExt as _};
use gpui::{App, Global};

use super::fade::Fades;
use super::theme::motion::QUICK;

/// Whether the system is set to reduce motion.
struct Reduced(bool);

impl Global for Reduced {}

/// Whether the UI is to change at once: not till `reduce` says so.
pub fn reduced(cx: &App) -> bool {
    cx.try_global::<Reduced>()
        .is_some_and(|&Reduced(reduced)| reduced)
}

/// How long a quick change takes: `QUICK`, or no time.
pub fn quick(cx: &App) -> Duration {
    taking(QUICK, cx)
}

/// How long a change takes that takes `over` where the UI moves: that, or
/// no time.
pub fn taking(over: Duration, cx: &App) -> Duration {
    if reduced(cx) { Duration::ZERO } else { over }
}

/// Have the UI change at once, or move again, from now on: gpui's tooltips
/// too, and what every window shows now.
pub fn reduce(reduce: bool, cx: &mut App) {
    if reduce != reduced(cx) {
        cx.set_global(Reduced(reduce));
        Fades::get(cx).fade_tooltips(cx);
        cx.refresh_windows();
    }
}

/// Move as the system is set to, now and whenever that changes. In the app
/// only: tests go by what they set.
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
            if cx.update(|cx| reduce(reduced, cx)).is_err() {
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
