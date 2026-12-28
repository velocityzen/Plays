//! Movement between player windows with the keyboard.
//!
//! - ⌥⌘1 to ⌥⌘9 bring the player window with that number to the front. The
//!   numbers follow the order in which the windows opened, until a window is
//!   moved (`window.move`).
//! - Ctrl+Tab and Ctrl+Shift+Tab go to the next and the previous window, and
//!   continue from the other end of the list.
//! - ⌘' returns to the window that was in front before (`window.recent`).
//! - The command `window.back` does the same, but each repeat goes back one
//!   window more, until another command runs.

use gpui::{AnyWindowHandle, App, Global};

use super::changes;
use super::history::FocusHistory;
use crate::api;
use crate::player_window::PlayerWindow;

/// The player windows, in the order ⌥⌘1 to ⌥⌘9 count them: the order they
/// opened, unless one was moved. Closed ones are left out as the list is
/// read.
#[derive(Default)]
struct Opened(Vec<AnyWindowHandle>);
impl Global for Opened {}

/// When each player window was last in front, to go back to.
#[derive(Default)]
struct History(FocusHistory<AnyWindowHandle>);
impl Global for History {}

/// Number the player windows as they open.
pub(super) fn number(cx: &mut App) {
    cx.observe_new::<PlayerWindow>(|_, window, cx| {
        if let Some(window) = window {
            let handle = window.window_handle();
            cx.default_global::<Opened>().0.push(handle);
            // Window → Move Window To has another number.
            changes::changed(cx);
        }
    })
    .detach();
}

/// `window`, a player window, came to the front.
pub(crate) fn note_front(window: AnyWindowHandle, cx: &mut App) {
    let open = cx.windows();
    let history = &mut cx.default_global::<History>().0;
    history.note(window, |other| !open.contains(&other));
}

/// The player window in front last, of those open.
pub(crate) fn last_front(cx: &App) -> Option<AnyWindowHandle> {
    let open = cx.windows();
    let history = cx.try_global::<History>()?;
    history.0.recent(None, |window| open.contains(&window))
}

/// Bring the player window that was in front last, before the window in
/// front, to the front: twice over, the one in front first.
pub(crate) fn recent(cx: &mut App) {
    let open = players(cx);
    let front = cx.active_window();
    let recent = cx
        .try_global::<History>()
        .and_then(|history| history.0.recent(front, |window| open.contains(&window)));
    if let Some(window) = recent {
        activate(window, cx);
    }
}

/// Bring the player window that was in front before the window in front
/// to the front; run again, with nothing else run between, the one before
/// that, and so on, passing those it has been to.
pub(crate) fn back(cx: &mut App) {
    let open = players(cx);
    let front = cx.active_window();
    let walking = api::previous_command(cx) == Some("window.back");
    let history = &mut cx.default_global::<History>().0;
    if let Some(window) = history.back(front, walking, |window| open.contains(&window)) {
        activate(window, cx);
    }
}

/// Put player window `window` at `place` (from 0) in the numbering, the
/// last place at most; those between move a place to make room.
pub(crate) fn move_to(window: AnyWindowHandle, place: usize, cx: &mut App) {
    let mut players = players(cx);
    let Some(at) = players.iter().position(|&open| open == window) else {
        return;
    };
    players.remove(at);
    players.insert(place.min(players.len()), window);
    cx.default_global::<Opened>().0 = players;
}

/// The player windows open, in the order they opened.
pub(crate) fn players(cx: &App) -> Vec<AnyWindowHandle> {
    let open = cx.windows();
    cx.try_global::<Opened>()
        .map(|opened| {
            opened
                .0
                .iter()
                .copied()
                .filter(|window| open.contains(window))
                .collect()
        })
        .unwrap_or_default()
}

/// The player windows open, frontmost first: as the system stacks them,
/// or, where it doesn't say, by when each was last in front, then in the
/// order they opened.
pub(crate) fn front_to_back(cx: &App) -> Vec<AnyWindowHandle> {
    let players = players(cx);
    let stacked: Vec<AnyWindowHandle> = match cx.window_stack() {
        Some(stack) => stack,
        None => (cx.try_global::<History>())
            .map(|history| history.0.newest_first().collect())
            .unwrap_or_default(),
    };
    let mut ordered: Vec<AnyWindowHandle> = (stacked.into_iter())
        .filter(|window| players.contains(window))
        .collect();
    for window in players {
        if !ordered.contains(&window) {
            ordered.push(window);
        }
    }
    ordered
}

/// Bring the player window `step` from the window in front to the front:
/// 1 for the next, -1 for the one before.
pub(crate) fn step(step: isize, cx: &mut App) {
    let players = players(cx);
    if let Some(window) = stepped(&players, cx.active_window(), step) {
        activate(window, cx);
    }
}

/// Bring `window` to the front.
pub(super) fn activate(window: AnyWindowHandle, cx: &mut App) {
    window
        .update(cx, |_, window, _| window.activate_window())
        .inspect_err(|err| log::warn!("can't bring a window to the front: {err:#}"))
        .ok();
}

/// The window `step` from `front` among `windows`, round and round; from a
/// window not among them (Settings, About), the first going forward and
/// the last going back.
fn stepped<T: Copy + PartialEq>(windows: &[T], front: Option<T>, step: isize) -> Option<T> {
    let count = isize::try_from(windows.len())
        .ok()
        .filter(|&count| count > 0)?;
    let at = match front.and_then(|front| windows.iter().position(|&window| window == front)) {
        Some(at) => (at as isize + step).rem_euclid(count),
        None if step > 0 => 0,
        None => count - 1,
    };
    windows.get(at as usize).copied()
}

#[cfg(test)]
#[path = "tests/windows.rs"]
mod tests;
