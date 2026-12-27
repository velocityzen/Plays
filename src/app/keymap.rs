//! The keymap, which binds keys to commands.
//!
//! The keys of each command come from the settings. The defaults are the keys
//! that the command itself defines. When the settings change, all keys are
//! bound again.
//!
//! The number keys are fixed:
//!
//! - 1 to 9 seek in the focused block.
//! - ⌘1 to ⌘9 go to the blocks of the front window.
//! - ⌥⌘1 to ⌥⌘9 go to the player windows.

use std::rc::Rc;

use gpui::{App, Global, KeyBinding};

use super::menus;
use crate::addresses;
use crate::api::commands::{block, playback, window};
use crate::cast::pairing_view;
use crate::hotkeys::Hotkeys;
use crate::palette;
use crate::settings::Settings;
use ui::components::name_sheet;
use ui::text_input;

/// The shortcuts in the keymap, to tell when Settings change them.
struct BoundHotkeys(Rc<Hotkeys>);
impl Global for BoundHotkeys {}

/// Put the commands' keys in the keymap, and show them in the menus.
pub(super) fn bind_keys(cx: &mut App) {
    let hotkeys = Hotkeys::of(cx.global::<Settings>());
    cx.clear_key_bindings();
    text_input::bind_keys(cx);
    addresses::bind_keys(cx);
    crate::block::bind_keys(cx);
    name_sheet::bind_keys(cx);
    pairing_view::bind_keys(cx);
    palette::bind_keys(cx);
    crate::settings_window::bind_keys(cx);
    cx.bind_keys(hotkeys.bindings());
    cx.bind_keys(number_keys());
    cx.set_global(BoundHotkeys(hotkeys));
    menus::set_menus(cx);
}

/// 1 to 9: the block in front, 10% to 90% through its file, where they
/// don't type. ⌘1 to ⌘9: the blocks of the window in front, as they're
/// read, while typing too. ⌥⌘1 to ⌥⌘9: the player windows, in the order
/// they opened, wherever they're pressed. None while Settings records a
/// shortcut.
fn number_keys() -> Vec<KeyBinding> {
    (1..=9)
        .flat_map(|n| {
            [
                KeyBinding::new(
                    &n.to_string(),
                    playback::seek_to_percent(n * 10),
                    Some("PlayerWindow && !TextInput && !Recording"),
                ),
                KeyBinding::new(
                    &format!("secondary-{n}"),
                    block::focus_number(n),
                    Some("PlayerWindow && !Recording"),
                ),
                KeyBinding::new(
                    &format!("secondary-alt-{n}"),
                    window::focus(n),
                    Some("!Recording"),
                ),
            ]
        })
        .collect()
}

/// Rebind when the shortcuts in Settings change.
pub(super) fn watch_hotkeys(cx: &mut App) {
    cx.observe_global::<Settings>(|cx| {
        let changed = cx
            .try_global::<BoundHotkeys>()
            .is_none_or(|bound| bound.0 != Hotkeys::of(cx.global::<Settings>()));
        if changed {
            bind_keys(cx);
        }
    })
    .detach();
}

#[cfg(test)]
#[path = "tests/keymap.rs"]
mod tests;
