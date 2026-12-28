//! The windows that come back when Plays starts again.
//!
//! The open windows, with their blocks and playlists, are saved in the private
//! file `session.json`: from time to time while Plays runs, and when it quits.
//! They therefore come back after a quit, after an update, and after a crash.
//! A window that the user closed does not come back.
//!
//! Every block comes back paused, also one that played or that was cast to a
//! device. The positions in the files are saved in `crate::progress`.
//!
//! A file that ends Plays while it opens would end the next launch too. Each
//! launch therefore marks all files in `session.json` as suspects before it
//! opens them, and does not open the files that were suspects already
//! ([`crate::block::SavedBlock`]).

use std::collections::VecDeque;

use gpui::{AnyWindowHandle, App, Global};
use serde::{Deserialize, Serialize};

use super::windows;
use crate::api::front_window;
use crate::block::{Folders, SavedBlock, Saving};
use crate::files::{self, Folder};
use crate::player_window::{PlayerWindow, PlayerWindowHandle, SavedWindow};
use crate::settings::Settings;

/// The file that the windows are saved in.
const FILE: &str = "session.json";

/// The windows as they are saved.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Session {
    /// The windows, with the one in front last.
    windows: Vec<Numbered>,
}

/// A window, and the number that the user goes to it by.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Numbered {
    /// Where it comes among the windows (`windows::players`), from 0.
    number: usize,
    window: SavedWindow,
}

/// What the file has, as far as this launch wrote it: written again only once
/// that changes.
#[derive(Default)]
enum Written {
    /// What an earlier launch left.
    #[default]
    Before,
    /// Nothing, as Settings say.
    Nothing,
    Session(Session),
}
impl Global for Written {}

/// Saves the windows that are open now.
///
/// If the user turned this off in Settings, the saved file is removed instead.
pub(super) fn note(saving: Saving, cx: &mut App) {
    let Some(path) = Folder::of(cx).file(FILE) else {
        return;
    };
    if !cx.global::<Settings>().bring_back_windows {
        if !matches!(cx.default_global(), Written::Nothing) {
            files::remove_soon(path, cx);
            cx.set_global(Written::Nothing);
        }
        return;
    }
    let players = windows::players(cx);
    let mut session = Session::default();
    let mut back_to_front = windows::front_to_back(cx);
    back_to_front.reverse();
    // The active one, though the system can stack another above it: one in
    // full screen in a Space of its own.
    if let Some(front) = front_window(cx).map(AnyWindowHandle::from) {
        back_to_front.retain(|&window| window != front);
        back_to_front.push(front);
    }
    for window in back_to_front {
        let number = players.iter().position(|&player| player == window);
        let (Some(number), Some(window)) = (number, PlayerWindowHandle::of(window)) else {
            continue;
        };
        let saved = window.update(cx, |player_window, window, cx| {
            player_window.note_saved(cx);
            player_window.saved(saving, window, cx)
        });
        let saved = saved.ok().flatten();
        (session.windows).extend(saved.map(|window| Numbered { number, window }));
    }
    if matches!(cx.default_global(), Written::Session(written) if *written == session) {
        return;
    }
    match serde_json::to_vec_pretty(&session) {
        Ok(json) => files::write_soon(path, json, cx),
        Err(err) => log::warn!("could not save {}: {err}", path.display()),
    }
    cx.set_global(Written::Session(session));
}

/// The windows that came back.
pub(super) struct BroughtBack {
    /// The one in front.
    pub front: PlayerWindowHandle,
    /// Those that go full screen, with the one in front last.
    full_screen: VecDeque<(PlayerWindowHandle, SavedWindow)>,
}

/// Has the windows in `waiting` go full screen, one after the other, and then
/// puts `front` in front again.
///
/// macOS takes only one window at a time to a Space of its own, and puts it in
/// front. The others wait until that one is there. Elsewhere, and over the
/// screen, they all go at once.
fn go_full_screen(
    mut waiting: VecDeque<(PlayerWindowHandle, SavedWindow)>,
    front: PlayerWindowHandle,
    cx: &mut App,
) {
    while let Some((window, saved)) = waiting.pop_front() {
        let entering = window.update(cx, |player_window, window, cx| {
            player_window.go_full_screen_as(&saved, window, cx);
            window
                .is_entering_fullscreen()
                .then(|| player_window.entered_full_screen(window, cx))
        });
        let Ok(Some(entered)) = entering else {
            continue;
        };
        cx.spawn(async move |cx| {
            // It isn't there, but on no way there either, if it was closed.
            entered.await.ok();
            cx.update(|cx| go_full_screen(waiting, front, cx)).ok();
        })
        .detach();
        return;
    }
    windows::activate(front.into(), cx);
}

impl BroughtBack {
    /// Has the windows that were in full screen go there again, and leaves
    /// `front` in front.
    pub fn go_full_screen(self, front: PlayerWindowHandle, cx: &mut App) {
        if !self.full_screen.is_empty() {
            go_full_screen(self.full_screen, front, cx);
        }
    }
}

/// Opens the windows that were open when Plays ended, none of them in full
/// screen yet ([`BroughtBack::go_full_screen`]).
///
/// Returns `None` if there are none, or if the user turned this off in
/// Settings.
pub(super) fn bring_back(cx: &mut App) -> Option<BroughtBack> {
    if !cx.global::<Settings>().bring_back_windows {
        return None;
    }
    let path = Folder::of(cx).file(FILE)?;
    let session: Session = files::read_json(&path);
    if session.windows.is_empty() {
        return None;
    }
    let mut suspects = session.clone();
    (suspects.windows.iter_mut())
        .flat_map(|saved| saved.window.blocks_mut())
        .for_each(SavedBlock::suspect);
    // Now, not soon: what opens next can end Plays.
    files::save_json(Some(&path), &suspects, None);

    let mut folders = Folders::default();
    let mut front = None;
    let mut full_screen = VecDeque::new();
    let mut opened = Vec::new();
    for saved in session.windows {
        match PlayerWindow::bring_back(&saved.window, &mut folders, cx) {
            Ok(window) => {
                // Until the system says which is in front, if it does.
                windows::note_front(window.into(), cx);
                opened.push((saved.number, window));
                if saved.window.is_full_screen() {
                    full_screen.push_back((window, saved.window));
                }
                front = Some(window);
            }
            Err(err) => log::warn!("can't bring back a window: {err:#}"),
        }
    }
    opened.sort_by_key(|&(number, _)| number);
    // They have numbers once they are open, after this.
    cx.defer(|cx| {
        for (at, (_, window)) in opened.into_iter().enumerate() {
            windows::move_to(window.into(), at, cx);
        }
    });
    front.map(|front| BroughtBack { front, full_screen })
}

#[cfg(test)]
#[path = "tests/session.rs"]
mod tests;
