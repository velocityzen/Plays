//! Reports changes in the app to everything that shows its state.
//!
//! The sources of changes are:
//!
//! - a finished command (`api::observe_done`)
//! - a player window that changes, closes, comes to the front, moves to
//!   another screen or enters full screen
//! - a change in a block (`BlockViewEvent::Changed`)
//! - the audio outputs, the cast devices, the settings, the screens and the
//!   list of recent files
//!
//! After a change, five parts check what they show: the menus
//! (`menus::look_again`), the events (`api::events::look`), the AirPlay
//! speakers (`now_playing::look`), the media controls of the system
//! (`media_session::look`) and the refresh rates of the screens
//! (`refresh_rate::look`). Several changes at the same time cause only one
//! check. There is no regular check without a change.

use gpui::{App, Context, Global, Window};

use super::{media_session, menus, now_playing, refresh_rate};
use crate::api;
use crate::audio::AudioEngine;
use crate::block::{BlockView, BlockViewEvent};
use crate::cast::Casting;
use crate::player_window::PlayerWindow;
use crate::recents;
use crate::screens;
use crate::settings::Settings;

/// Follow what tells of a change, from now on.
pub(super) fn watch(cx: &mut App) {
    api::observe_done(cx, changed).detach();
    cx.observe_new(
        |_: &mut PlayerWindow, window: Option<&mut Window>, cx: &mut Context<PlayerWindow>| {
            cx.observe_self(|_, cx| changed(cx)).detach();
            if let Some(window) = window {
                watch_window(window, cx);
            }
        },
    )
    .detach();
    cx.observe_new(|_: &mut BlockView, _, cx: &mut Context<BlockView>| {
        cx.subscribe_self(|_, event: &BlockViewEvent, cx| {
            if matches!(event, BlockViewEvent::Changed) {
                changed(cx);
            }
        })
        .detach();
    })
    .detach();
    cx.on_window_closed(changed).detach();
    cx.observe_global::<AudioEngine>(changed).detach();
    cx.observe_global::<Casting>(changed).detach();
    cx.observe_global::<Settings>(changed).detach();
    recents::observe(cx, changed);
    screens::on_change(cx, changed).detach();
}

/// Tell of a change as the player window in `window` comes to the front
/// or leaves it, and as it moves to another screen or goes full screen or
/// back: not as it moves or is resized on its screen.
fn watch_window(window: &mut Window, cx: &mut Context<PlayerWindow>) {
    cx.observe_window_activation(window, |_, _, cx| changed(cx))
        .detach();
    let mut placed = (screens::of(window, cx), window.is_fullscreen());
    cx.observe_window_bounds(window, move |_, window, cx| {
        let now = (screens::of(window, cx), window.is_fullscreen());
        if now != placed {
            placed = now;
            changed(cx);
        }
    })
    .detach();
}

/// Whether the menus and the events look again once the current event is
/// handled.
#[derive(Default)]
struct Looking(bool);

impl Global for Looking {}

/// Something changed: the menus and the events look again once the
/// current event is handled, as a window or block can't be read while
/// it's being changed. Once however often it's told in one event.
pub(super) fn changed(cx: &mut App) {
    if cx.default_global::<Looking>().0 {
        return;
    }
    cx.global_mut::<Looking>().0 = true;
    cx.defer(|cx| {
        cx.global_mut::<Looking>().0 = false;
        menus::look_again(cx);
        api::events::look(cx);
        now_playing::look(cx);
        media_session::look(cx);
        refresh_rate::look(cx);
    });
}

#[cfg(test)]
#[path = "tests/changes.rs"]
mod tests;
