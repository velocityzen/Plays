//! The sheets that open over a player window.
//!
//! A sheet asks for a URL, a label, a command from the palette, or the PIN of
//! a TV or a speaker. The [`PlayerWindow`] requests a sheet with [`Ask`], and
//! the view of the window shows it. The view then passes the answer on as a
//! command or as a call to the [`PlayerWindow`].
//!
//! When a sheet closes, the window gets the keys again. The view keeps the
//! sheet until it has faded out.

use gpui::prelude::*;
use gpui::{AnyView, App, Context, Entity, EntityId, StyleRefinement, Subscription, Window};
use serde_json::json;

use super::pairing::{Pin, Then};
use super::{Ask, PlayerWindow, PlayerWindowView, parse_label};
use crate::addresses::{AddressEvent, AddressSheet, Purpose};
use crate::api::{self, Run, Target};
use crate::audio::AudioEngine;
use crate::block::cast_to;
use crate::cast::pairing_view::{PairingEvent, PairingSheet};
use crate::palette::{Listing, PaletteEvent, PaletteView};
use media::Source;
use ui::components::name_sheet::{NameEvent, NameSheet};
use ui::sentence::capitalized;

/// The sheets over a window, each up till it's answered or dismissed, and
/// kept as it fades out.
#[derive(Default)]
pub(super) struct Sheets {
    /// "Open URL".
    open_url: Option<(Entity<AddressSheet>, Subscription)>,
    /// What to call the window, or one of its blocks.
    naming: Option<(Entity<NameSheet>, Subscription)>,
    /// The command palette, or Go to….
    palette: Option<(Entity<PaletteView>, Subscription)>,
    /// The PIN a TV or speaker shows.
    pairing: Option<Pairing>,
}

impl Sheets {
    /// Whether Open URL is up.
    pub(super) fn open_url_up(&self, cx: &App) -> bool {
        (self.open_url.as_ref()).is_some_and(|(sheet, _)| sheet.read(cx).sheet().is_up())
    }

    /// Let go of those that have faded out.
    fn drop_gone(&mut self, cx: &App) {
        (self.open_url).take_if(|(sheet, _)| sheet.read(cx).sheet().is_gone(cx));
        (self.naming).take_if(|(sheet, _)| sheet.read(cx).sheet().is_gone(cx));
        (self.palette).take_if(|(palette, _)| palette.read(cx).sheet().is_gone(cx));
        (self.pairing).take_if(|pairing| pairing.sheet.read(cx).sheet().is_gone(cx));
    }
}

/// The sheet asking for a PIN, and what's done once paired.
struct Pairing {
    sheet: Entity<PairingSheet>,
    /// None once it's done with.
    then: Option<Then>,
    _events: Subscription,
}

impl PlayerWindowView {
    /// Ask for what `ask` says, in a sheet over the window.
    pub(super) fn ask(&mut self, ask: &Ask, window: &mut Window, cx: &mut Context<Self>) {
        match ask {
            Ask::Palette(listing) => self.show_palette(listing.clone(), window, cx),
            Ask::OpenUrl => self.show_open_url(window, cx),
            Ask::Label => self.ask_for_label(window, cx),
            Ask::BlockLabel(id) => self.ask_for_block_label(*id, window, cx),
            Ask::Pin(pin) => self.ask_for_pin(pin.clone(), window, cx),
        }
    }

    /// A sheet is done with: the window takes the keys back.
    pub(super) fn take_keys_back(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(self.player_window.read(cx).focus_handle());
        cx.notify();
    }

    /// The sheets open over the window: Open URL, its name, the palette,
    /// a TV's PIN. Each covers the window, cached: drawn again only once it
    /// changes, not each time a block plays a frame.
    pub(super) fn sheets_up(&mut self, cx: &App) -> Vec<AnyView> {
        self.sheets.drop_gone(cx);
        let open_url = self.sheets.open_url.as_ref().map(|(sheet, _)| sheet);
        let naming = self.sheets.naming.as_ref().map(|(sheet, _)| sheet);
        let palette = self.sheets.palette.as_ref().map(|(palette, _)| palette);
        let pairing = self.sheets.pairing.as_ref().map(|pairing| &pairing.sheet);
        open_url
            .map(|view| view.clone().into())
            .into_iter()
            .chain(naming.map(|view| view.clone().into()))
            .chain(palette.map(|view| view.clone().into()))
            .chain(pairing.map(|view| view.clone().into()))
            .map(|sheet: AnyView| {
                sheet.cached(
                    StyleRefinement::default()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                )
            })
            .collect()
    }

    /// Show the palette listing `listing`. Focuses the one up already, if
    /// it lists the same, or puts this one in its place.
    fn show_palette(&mut self, listing: Listing, window: &mut Window, cx: &mut Context<Self>) {
        let commands = matches!(listing, Listing::Commands { .. });
        if let Some((palette, _)) = &self.sheets.palette
            && palette.read(cx).sheet().is_up()
            && palette.read(cx).lists_commands() == commands
        {
            palette.update(cx, |palette, cx| palette.focus(window, cx));
            return;
        }
        let here = Target {
            window: Some(self.player_window.read(cx).id().to_string()),
            block: None,
        };
        let before = (self.sheets.palette.as_ref()).map(|(palette, _)| palette.read(cx).sheet());
        let palette = cx.new(|cx| PaletteView::new(here, listing, before, window, cx));
        let subscription = cx.subscribe_in(&palette, window, |this, _, event, window, cx| {
            this.take_keys_back(window, cx);
            match event {
                PaletteEvent::Run(invocation) => api::dispatch(invocation.clone(), cx),
                PaletteEvent::Dismiss => {}
            }
        });
        self.sheets.palette = Some((palette, subscription));
        cx.notify();
    }

    /// The palette, while it's up.
    #[cfg(test)]
    pub(crate) fn palette(&self, cx: &App) -> Option<Entity<PaletteView>> {
        (self.sheets.palette.as_ref())
            .map(|(palette, _)| palette.clone())
            .filter(|palette| palette.read(cx).sheet().is_up())
    }

    /// Show Open URL's sheet, or focus the one up already.
    fn show_open_url(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((sheet, _)) = &self.sheets.open_url
            && sheet.read(cx).sheet().is_up()
        {
            sheet.update(cx, |sheet, cx| sheet.focus(window, cx));
            return;
        }
        let before = (self.sheets.open_url.as_ref()).map(|(sheet, _)| sheet.read(cx).sheet());
        let sheet = cx.new(|cx| AddressSheet::new(Purpose::Open, None, before, window, cx));
        let subscription = cx.subscribe_in(&sheet, window, |this, _, event, window, cx| {
            if let AddressEvent::Confirm(sources) = event {
                let urls: Vec<String> = sources.iter().map(Source::address).collect();
                this.send("app.open", json!({"urls": urls}), cx);
            }
            this.take_keys_back(window, cx);
        });
        self.sheets.open_url = Some((sheet, subscription));
        cx.notify();
    }

    /// Ask what to call the window, holding its label.
    fn ask_for_label(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let label = self.player_window.read(cx).label().map(str::to_owned);
        self.ask_name(
            "rename-window",
            "Rename Window",
            label.as_deref(),
            window,
            cx,
            |this, label, cx| {
                if PlayerWindow::label_taken(label, cx) {
                    return Err(format!("Another window is called {label}."));
                }
                this.send("window.rename", json!({"label": label}), cx);
                Ok(())
            },
        );
    }

    /// Ask what to call the block `id`, holding its label.
    fn ask_for_block_label(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(block) = self.player_window.read(cx).block(id) else {
            return;
        };
        let label = block.read(cx).label().map(str::to_owned);
        self.ask_name(
            "rename-block",
            "Rename Block",
            label.as_deref(),
            window,
            cx,
            move |this, label, cx| {
                if this.player_window.read(cx).block_label_taken(label, id, cx) {
                    return Err(format!("Another block is called {label}."));
                }
                this.player_window.update(cx, |player_window, cx| {
                    player_window.send_to_block(id, "block.rename", json!({"label": label}), cx);
                });
                Ok(())
            },
        );
    }

    /// Ask for a name in a sheet `id` titled `title`, holding `name`, and
    /// hand the name typed, trimmed, to `name_it`, which says why it won't
    /// do, as `parse_label` may, the sheet staying up. Focuses the sheet up
    /// already, if one is.
    fn ask_name(
        &mut self,
        id: &'static str,
        title: &'static str,
        name: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
        name_it: impl Fn(&Self, &str, &mut Context<Self>) -> Result<(), String> + 'static,
    ) {
        if let Some((sheet, _)) = &self.sheets.naming
            && sheet.read(cx).sheet().is_up()
        {
            sheet.update(cx, |sheet, cx| sheet.focus(window, cx));
            return;
        }
        let before = (self.sheets.naming.as_ref()).map(|(sheet, _)| sheet.read(cx).sheet());
        let sheet = cx.new(|cx| NameSheet::new(id, title, name, before, window, cx));
        let subscription =
            cx.subscribe_in(&sheet, window, move |this, sheet, event, window, cx| {
                if let NameEvent::Name(name) = event
                    && let Err(why) = parse_label(name)
                        .map_err(|why| format!("{}.", capitalized(&why)))
                        .and_then(|name| name_it(this, name, cx))
                {
                    sheet.update(cx, |sheet, cx| sheet.show_error(why, cx));
                    return;
                }
                sheet.update(cx, |sheet, cx| sheet.close(cx));
                this.take_keys_back(window, cx);
            });
        self.sheets.naming = Some((sheet, subscription));
        cx.notify();
    }

    /// Ask for the PIN `pin` names: in place of the sheet asking for
    /// another TV's, but not of one asking for any while a speaker asks.
    fn ask_for_pin(&mut self, pin: Pin, window: &mut Window, cx: &mut Context<Self>) {
        let before = (self.sheets.pairing.as_ref()).map(|pairing| pairing.sheet.read(cx).sheet());
        if before.is_some_and(|sheet| sheet.is_up()) && matches!(pin.then, Then::Play(_)) {
            return;
        }
        let sheet = cx.new(|cx| PairingSheet::new(pin.name, pin.asks, pin.start, before, cx));
        let events = cx.subscribe_in(&sheet, window, |this, _, event, window, cx| {
            let Some(then) = (this.sheets.pairing.as_mut()).and_then(|it| it.then.take()) else {
                return;
            };
            match (event, then) {
                (PairingEvent::Paired, Then::Cast { block, device }) => {
                    let Run(cast) = cast_to(Some(&device));
                    this.player_window.update(cx, |player_window, cx| {
                        player_window.send_to_block(block, &cast.command, cast.args, cx);
                    });
                }
                (PairingEvent::Paired, Then::Play(_)) => AudioEngine::retry_after_pairing(cx),
                // Not paired with: the sound doesn't wait for it, silent.
                // Once this window is done updating, as it may be one.
                (PairingEvent::Dismiss, Then::Play(device)) => {
                    cx.defer(move |cx| AudioEngine::unpick(&device.id, cx));
                }
                (PairingEvent::Dismiss, Then::Cast { .. }) => {}
            }
            this.take_keys_back(window, cx);
        });
        self.sheets.pairing = Some(Pairing {
            sheet,
            then: Some(pin.then),
            _events: events,
        });
        cx.notify();
    }

    /// The sheet asking for a PIN, while it's up.
    #[cfg(test)]
    pub(crate) fn pairing(&self, cx: &App) -> Option<Entity<PairingSheet>> {
        (self.sheets.pairing.as_ref())
            .map(|pairing| pairing.sheet.clone())
            .filter(|sheet| sheet.read(cx).sheet().is_up())
    }
}

#[cfg(test)]
#[path = "tests/sheets_view.rs"]
mod tests;
