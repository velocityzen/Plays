//! The caches of decoded frames of all players.
//!
//! The players of one file share the cache of that file, and all caches share a
//! limit for their memory. [`FrameCaches`] holds the table of the caches. Each
//! block brings its player here after the player advanced or found out
//! something.

use futures::StreamExt;
use futures::channel::mpsc::{self, UnboundedReceiver};
use gpui::{App, Global};
use media::frame_cache::{Files, Pressure, Sharing};
use media::{Picture, Player};

/// The table of the frame caches of the app.
pub struct FrameCaches(Files);

impl Default for FrameCaches {
    fn default() -> Self {
        Self(Files::new(Sharing::SHARED))
    }
}

impl Global for FrameCaches {}

impl FrameCaches {
    /// Makes `player` share its frames with the other players of its file, and
    /// divides the memory again if the player needs more or less.
    ///
    /// Call this after each [`Player::tick`] and [`Player::hear`]. Most calls
    /// have nothing to do.
    pub fn share(player: &mut Player, cx: &mut App) {
        if !player.has_frames_to_share() {
            return;
        }
        let gone = player.share_frames(&mut cx.global_mut::<Self>().0);
        let_go(gone, cx);
    }

    /// Divides the memory again if a player closed, so that the other players
    /// get its part.
    pub fn settle(cx: &mut App) {
        if cx.global::<Self>().0.needs_balance() {
            let gone = cx.global_mut::<Self>().0.balance();
            let_go(gone, cx);
        }
    }

    /// Starts to follow the memory pressure of the system. The caches keep
    /// fewer frames while it is high.
    pub fn follow_pressure(cx: &mut App) {
        let (told, pressures) = mpsc::unbounded();
        media::pressure::watch(move |pressure| {
            let _ = told.unbounded_send(pressure);
        });
        Self::follow(pressures, cx);
    }

    /// Have the caches keep as many frames as the latest of `pressures` allows.
    fn follow(mut pressures: UnboundedReceiver<Pressure>, cx: &mut App) {
        cx.spawn(async move |cx| {
            while let Some(pressure) = pressures.next().await {
                let limited = cx.update(|cx| {
                    let gone = cx.global_mut::<Self>().0.set_pressure(pressure);
                    let_go(gone, cx);
                });
                if limited.is_err() {
                    break;
                }
            }
        })
        .detach();
    }
}

/// Drop `pictures` in the background: those on the GPU take a while to go.
fn let_go(pictures: Vec<Picture>, cx: &App) {
    if !pictures.is_empty() {
        let gone = async move { drop(pictures) };
        cx.background_executor().spawn(gone).detach();
    }
}

#[cfg(test)]
#[path = "tests/frame_caches.rs"]
mod tests;
