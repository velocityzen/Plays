//! What changes in the app, as each thing that changes tells of it: each
//! command done (`api::observe_done`), a player window changing, closing,
//! coming to the front, moving to another screen or going full screen, a
//! block's change record (`BlockViewEvent::Changed`), the audio engine's
//! outputs, the devices found to cast to, Settings, the screens, and the
//! files played lately. Each has the menus
//! (`menus::look_again`), the events (`api::events::look`) and the AirPlay
//! speakers that show what plays (`now_playing::look`) look again, once
//! however many tell in one go, never by looking from time to time.

use gpui::{App, Context, Global, Window};

use super::{menus, now_playing};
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
    });
}

#[cfg(test)]
#[path = "tests/changes.rs"]
mod tests;
