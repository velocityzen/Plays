//! Pairs with a device that needs a PIN or a password.
//!
//! The device is a TV to which a block was cast, or a speaker for the sound.
//! After the pairing, the block casts to the TV again, or the sound plays
//! through the speaker. If the user does not pair with a speaker, it is no
//! longer selected. A sheet over the window asks for the PIN or the password.
//!
//! This module also asks the user whether to trust a device that shows another
//! certificate than before.

use std::sync::Arc;

use gpui::{Context, Entity, EntityId, PromptButton, PromptLevel, Window};

use crate::api::Run;
use crate::block::{Block, cast_to};
use crate::cast::pairing::StartPairing;
use crate::cast::target::Asks;
use crate::cast::{Casting, Device};
use crate::player_window::{Ask, PlayerWindow, PlayerWindowEvent};
use crate::settings::AudioDevice;

/// A pairing that the user must finish: the name of the device, what it needs,
/// how to start, and what to do afterward.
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
    /// Asks the user whether to trust `device`, which shows another
    /// certificate than before. `view` is the block that was cast to it.
    ///
    /// If the user agrees, the certificate that the device shows next is
    /// accepted, and the block casts to it again.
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

    /// Asks the user to pair with `device`, to which the block `view` was
    /// cast.
    ///
    /// After the pairing, the block casts there again from its current
    /// position. A request for another TV replaces the sheet.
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

    /// Asks the user to pair with an audio output.
    ///
    /// `asks` says what the device needs, and `start` starts the pairing.
    /// After the pairing, all outputs that use `device` play through it.
    /// Nothing happens while another sheet asks for a PIN.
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
