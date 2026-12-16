//! Pairing with what asked for the PIN it shows, or its password: the TV a
//! block was cast to, cast there again once it's paired, or a speaker the
//! sound was to
//! play through, played through then, and not paired with, no longer
//! picked. A sheet over the window, which its `PlayerWindow` asks for and
//! what draws it holds while it's up (`sheets_view`). And trusting a TV
//! that shows another certificate than before, once the user says to.

use std::sync::Arc;

use gpui::{Context, Entity, EntityId, PromptButton, PromptLevel, Window};

use crate::api::Run;
use crate::block::{Block, cast_to};
use crate::cast::pairing::StartPairing;
use crate::cast::target::Asks;
use crate::cast::{Casting, Device};
use crate::player_window::{Ask, PlayerWindow, PlayerWindowEvent};
use crate::settings::AudioDevice;

/// What to pair with: what it's called, what it asks for, how pairing
/// starts, and what's done once paired.
#[derive(Clone)]
pub struct Pin {
    pub(in crate::player_window) name: String,
    pub(in crate::player_window) asks: Asks,
    pub(in crate::player_window) start: StartPairing,
    pub(in crate::player_window) then: Then,
}

/// What's done once paired.
#[derive(Clone)]
pub(in crate::player_window) enum Then {
    /// Cast the block to the device again.
    Cast { block: EntityId, device: Device },
    /// Play the audio outputs that want this device through it; not
    /// paired with, they no longer want it.
    Play(AudioDevice),
}

impl PlayerWindow {
    /// Ask whether to trust `device`, which the block `view` was cast to
    /// and which shows another certificate than when Plays last played on
    /// it. Once the user says to, the one it shows next is taken, and the
    /// block is cast there again (`cast.to`).
    pub fn trust(
        &mut self,
        view: &Entity<Block>,
        device: Device,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let message = format!("Trust {}?", device.name);
        let detail = "It shows another certificate than when Plays last played on it. \
                      Something on the network may pose as it to get what you play. \
                      Trust it only if it was reset or repaired.";
        let buttons = [PromptButton::ok("Trust"), PromptButton::cancel("Cancel")];
        let answer = window.prompt(PromptLevel::Warning, &message, Some(detail), &buttons, cx);
        let view = view.downgrade();
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = this.update(cx, |player_window, cx| {
                if let Err(why) = Casting::trust(cx, &device) {
                    let note = format!("Can't trust {}: {why}", device.name);
                    let _ = view.update(cx, |view, cx| view.note(note, cx));
                    return;
                }
                let Run(cast) = cast_to(Some(&device));
                player_window.send_to_block(view.entity_id(), &cast.command, cast.args, cx);
            });
        })
        .detach();
    }

    /// Pair with `device`, which the block `view` was cast to; it's cast
    /// there again (`cast.to`), from where it is then, once paired. Another
    /// TV asked for meanwhile takes the sheet's place.
    pub fn pair(&mut self, view: &Entity<Block>, device: Device, cx: &mut Context<Self>) {
        let target = match Casting::target(cx, &device) {
            Ok(target) => target,
            Err(why) => {
                let note = format!("Can't pair with {}: {why}", device.name);
                view.update(cx, |view, cx| view.note(note, cx));
                return;
            }
        };
        let asks = target.asks(&device);
        let start: StartPairing = {
            let device = device.clone();
            Arc::new(move || target.pair(&device))
        };
        let block = view.entity_id();
        let name = device.name.clone();
        let then = Then::Cast { block, device };
        cx.emit(PlayerWindowEvent::Ask(Ask::Pin(Pin {
            name,
            asks,
            start,
            then,
        })));
    }

    /// Pair with audio output `device`, which wants the PIN it shows, or
    /// its password, as `asks` says, starting with `start`; the outputs
    /// that want it play through it once paired. Not while another sheet
    /// asking for a PIN is up.
    pub fn pair_output(
        &mut self,
        device: AudioDevice,
        asks: Asks,
        start: StartPairing,
        cx: &mut Context<Self>,
    ) {
        let name = device.name.clone();
        let then = Then::Play(device);
        cx.emit(PlayerWindowEvent::Ask(Ask::Pin(Pin {
            name,
            asks,
            start,
            then,
        })));
    }
}
