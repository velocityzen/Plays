//! The window or the block that a command acts on.
//!
//! Every player window and every block has an id. It keeps the id while it is
//! open, and no other window or block ever gets the same id. A block also
//! keeps its id when it moves to another window.
//!
//! A command names its window or block with a [`Target`]. Without a name, it
//! acts on the window in front, or on the active block in it, which is the
//! block that gets the keys.
//!
//! A name is one of these, in this order:
//!
//! 1. An id.
//! 2. A label.
//! 3. A number, from 1. Windows have the numbers of ⌥⌘1 to ⌥⌘9, and blocks
//!    have their order in the grid.
//! 4. The end of an id, if only one id ends in it.

use gpui::{AnyWindowHandle, App, Context, Entity, Window};
use serde::{Deserialize, Serialize};

use super::{Error, Scope};
use crate::app::{last_front, player_windows};
use crate::block::Block;
use crate::id::Id;
use crate::player_window::PlayerWindow;
use crate::player_window::PlayerWindowHandle;
use crate::player_window::all::Blocks;

/// The names of the window and the block that a command acts on.
///
/// A name can be an id, a label, a number from 1, or the end of an id. `None`
/// means the window in front, or the active block of the window.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<String>,
}

impl Target {
    /// Returns `true` if the target names no window and no block.
    pub fn is_empty(&self) -> bool {
        self.window.is_none() && self.block.is_none()
    }
}

/// The id and the label of a thing that a name can refer to.
pub struct Named<'a> {
    pub id: Id,
    pub label: Option<&'a str>,
}

/// Finds the thing that `name` refers to, and returns its index in `among`.
///
/// `what` is the kind of thing, such as `block`, for the error. `positions`
/// holds indexes into `among`, in the order in which the things are numbered.
///
/// It tries an id first, then a label, then a number from 1, and last the end
/// of an id. A `#` before the number, such as `#3`, finds a thing only by its
/// number. A name of digits alone never matches the end of an id. With three
/// windows, `5` is therefore not found, even if an id ends in 5.
///
/// Returns [`Error::NotFound`] if nothing has the name. Returns
/// [`Error::Ambiguous`] if more than one label or more than one end of an id
/// matches.
pub fn pick(what: &str, name: &str, among: &[Named], positions: &[usize]) -> Result<usize, Error> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::not_found(what, "with no name"));
    }
    if let Some(number) = name.strip_prefix('#') {
        let place = number.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
        return place
            .and_then(|place| positions.get(place).copied())
            .ok_or_else(|| Error::not_found(what, name));
    }
    if let Some(at) = among.iter().position(|named| named.id.to_string() == name) {
        return Ok(at);
    }
    if let Some(at) = one_of(what, name, among, |named| named.label == Some(name))? {
        return Ok(at);
    }
    let place = name.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
    if let Some(&at) = place.and_then(|place| positions.get(place)) {
        return Ok(at);
    }
    if name.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(Error::not_found(what, name));
    }
    let end = name.to_ascii_lowercase();
    one_of(what, name, among, |named| {
        named.id.to_string().ends_with(&end)
    })?
    .ok_or_else(|| Error::not_found(what, name))
}

/// The one of `among` that `matches`, if any; an error if several do.
fn one_of(
    what: &str,
    name: &str,
    among: &[Named],
    matches: impl Fn(&Named) -> bool,
) -> Result<Option<usize>, Error> {
    let found: Vec<usize> = (0..among.len()).filter(|&at| matches(&among[at])).collect();
    match found[..] {
        [] => Ok(None),
        [at] => Ok(Some(at)),
        _ => Err(Error::Ambiguous {
            what: what.to_owned(),
            name: name.to_owned(),
            matches: found.iter().map(|&at| among[at].id.to_string()).collect(),
        }),
    }
}

/// Returns the player windows, in the order that ⌥⌘1 to ⌥⌘9 number them.
pub fn windows(cx: &App) -> Vec<PlayerWindowHandle> {
    player_windows(cx)
        .into_iter()
        .filter_map(PlayerWindowHandle::of)
        .collect()
}

/// Returns the player window in front, or `None` if none is open.
///
/// If the active window is not a player window, such as Settings, this is the
/// frontmost player window. If the system does not know the order of the
/// windows, it is the one that was in front last. If that is not known either,
/// it is any player window.
pub fn front_window(cx: &App) -> Option<PlayerWindowHandle> {
    let open = cx.windows();
    let player = |window: AnyWindowHandle| {
        open.contains(&window)
            .then(|| PlayerWindowHandle::of(window))
            .flatten()
    };
    cx.active_window()
        .and_then(player)
        .or_else(|| {
            cx.window_stack()
                .unwrap_or_default()
                .into_iter()
                .find_map(player)
        })
        .or_else(|| last_front(cx).and_then(player))
        .or_else(|| open.iter().copied().find_map(player))
}

/// Returns the window that `target` names, or the player window in front.
pub fn window(target: &Target, cx: &App) -> Result<PlayerWindowHandle, Error> {
    let Some(name) = &target.window else {
        return front_window(cx).ok_or_else(|| Error::not_found("window", "in front"));
    };
    let windows: Vec<(PlayerWindowHandle, &PlayerWindow)> = windows(cx)
        .into_iter()
        .filter_map(|window| Some((window, window.read(cx).ok()?)))
        .collect();
    let named: Vec<Named> = windows
        .iter()
        .map(|(_, player_window)| Named {
            id: player_window.id(),
            label: player_window.label(),
        })
        .collect();
    let positions: Vec<usize> = (0..named.len()).collect();
    let at = pick("window", name, &named, &positions)?;
    Ok(windows[at].0)
}

/// Returns the block that `target` names, and its window.
///
/// If the target also names a window, the block must be in that window. If
/// not, an id, a label or the end of an id finds a block in any window. A
/// number counts only the blocks of the window in front.
///
/// If the target names no block, this is the active block of the named window,
/// or of the window in front.
pub fn block(target: &Target, cx: &App) -> Result<(PlayerWindowHandle, Entity<Block>), Error> {
    let Some(name) = &target.block else {
        let window = window(target, cx)?;
        let active = read(window, cx)?.active_player();
        let id = || read(window, cx).map(PlayerWindow::id);
        return match active {
            Some(block) => Ok((window, block)),
            None => Err(Error::not_found("block", format!("in window {}", id()?))),
        };
    };
    let (windows, front) = match target.window {
        Some(_) => (vec![window(target, cx)?], 0),
        None => {
            let windows = windows(cx);
            let front = front_window(cx).and_then(|front| windows.iter().position(|w| *w == front));
            (windows, front.unwrap_or(usize::MAX))
        }
    };
    let mut blocks = Vec::new();
    let mut positions = Vec::new();
    for (at, window) in windows.into_iter().enumerate() {
        for block in read(window, cx)?.all_blocks() {
            if at == front {
                positions.push(blocks.len());
            }
            blocks.push((window, block));
        }
    }
    let named: Vec<Named> = blocks
        .iter()
        .map(|(_, block)| {
            let view = block.read(cx);
            Named {
                id: view.id(),
                label: view.label(),
            }
        })
        .collect();
    let at = pick("block", name, &named, &positions)?;
    Ok(blocks.swap_remove(at))
}

/// Returns the content of `window`. Fails if the window has closed.
pub fn read(window: PlayerWindowHandle, cx: &App) -> Result<&PlayerWindow, Error> {
    window.read(cx).map_err(|_| closed())
}

/// Runs `f` on the window that `target` names, or on the player window in
/// front.
pub fn in_window<R>(
    target: &Target,
    cx: &mut App,
    f: impl FnOnce(&mut PlayerWindow, &mut Window, &mut Context<PlayerWindow>) -> Result<R, Error>,
) -> Result<R, Error> {
    let window = window(target, cx)?;
    window.update(cx, f).map_err(|_| closed())?
}

/// Returns the blocks that a command with the scope `scope` acts on.
///
/// For [`Scope::EveryBlock`], these are the blocks of every player window. For
/// other scopes, they are the blocks of the window that `target` names, or of
/// the window in front.
pub fn blocks(target: &Target, scope: Scope, cx: &App) -> Result<Blocks, Error> {
    if scope == Scope::EveryBlock {
        return Ok(Blocks::everywhere(cx));
    }
    let window = window(target, cx)?;
    read(window, cx)?;
    Ok(Blocks::of(window, cx))
}

/// Runs `f` on the block that `target` names, or on the active block.
pub fn on_block<R>(
    target: &Target,
    cx: &mut App,
    f: impl FnOnce(&mut Block, &mut Window, &mut Context<Block>) -> Result<R, Error>,
) -> Result<R, Error> {
    let (window, block) = block(target, cx)?;
    window
        .update(cx, |_, window, cx| {
            block.update(cx, |block, cx| f(block, window, cx))
        })
        .map_err(|_| closed())?
}

/// Returns the result of `read` for the block that `target` names, or for the
/// active block.
pub fn read_block<R>(
    target: &Target,
    cx: &App,
    read: impl FnOnce(&Block, &App) -> R,
) -> Result<R, Error> {
    let (_, block) = block(target, cx)?;
    Ok(read(block.read(cx), cx))
}

pub(super) fn closed() -> Error {
    Error::failed("the window has closed")
}

#[cfg(test)]
#[path = "tests/target.rs"]
mod tests;
