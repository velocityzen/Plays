//! Selects the audio output for the blocks of a window.
//!
//! A block plays through the output of its window, unless the user selected an
//! output for this block. The user does this in the menu of the block, or with
//! Audio → Block Output Device. The block keeps that output when it moves to
//! another window.
//!
//! A window plays through the output of the app, or through the speakers of a
//! screen. The speakers of a screen are the output with its name, because
//! macOS names HDMI and DisplayPort outputs after their screens. The speakers
//! of a laptop also belong to its own screen.
//!
//! If the command Output Device sends the window to another screen, the window
//! uses the speakers of that screen until it comes back. For the screen of a
//! laptop, this is so only if Settings say Always. If the window moves in a
//! different way, it uses the speakers there only if it used those of a screen
//! before. The sound therefore stays on headphones, Bluetooth and AirPlay
//! outputs. For a new window, the output of the app decides this.
//!
//! Settings → Audio can turn this off, or set a single screen to Never or
//! Always. With Always, the window uses the speakers of that screen, whatever
//! it used before. Never is for screens whose output has no speakers.

use std::sync::Arc;

use gpui::{App, Context, Entity, EntityId, Window};

use crate::audio::{AudioEngine, OutputLease, Route};
use crate::block::Block;
use crate::player_window::{PlayerWindow, PlayerWindowHandle};
use crate::screens::{self, Screen};
use crate::settings::{AudioDevice, Save, ScreenSpeakers, Settings};
use media::Mixer;
use media::output::DeviceInfo;

impl PlayerWindow {
    /// Returns the speakers of a screen that the window plays through, or
    /// `None` if it uses the output of the app.
    pub fn screen_sound(&self) -> Option<&AudioDevice> {
        self.screen_sound.as_ref().map(OutputLease::device)
    }

    /// The mixer its blocks without a device of their own play into.
    pub(in crate::player_window) fn mixer(&self, cx: &App) -> Option<Arc<Mixer>> {
        match &self.screen_sound {
            Some(lease) => Some(lease.mixer().clone()),
            None => AudioEngine::mixer(cx),
        }
    }

    /// Sets the audio output of the block `id`. If `device` is `None`, the
    /// block uses the output of its window.
    ///
    /// If the block already uses the output of its window, `None` applies to
    /// the window. If the window uses the speakers of a screen, that screen is
    /// then set to Never in Settings. All windows that use these speakers go
    /// back to the output of the app.
    pub fn set_block_sound(
        &mut self,
        id: EntityId,
        device: Option<AudioDevice>,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self
            .blocks
            .iter()
            .find(|block| block.entity_id() == id)
            .cloned()
        else {
            return;
        };
        let old = view.read(cx).sound_device().cloned();
        let ids = (old.as_ref(), device.as_ref());
        if ids.0.map(|old| &old.id) == ids.1.map(|device| &device.id) {
            // Same as the App, picked as the window follows a screen's
            // speakers.
            if device.is_none() {
                self.unfollow(cx);
            }
            return;
        }
        let own = device.and_then(|device| AudioEngine::lease(&device, cx));
        let mixer = self.mixer(cx);
        let screen = self.screen_sound().cloned();
        // It lets go of the old once it has left it.
        view.update(cx, |view, _| view.play_into(mixer, own, screen));
        cx.notify();
    }

    /// Same as the App, picked for one of its blocks as it follows a
    /// screen's speakers: the screen is set to Never, and every window
    /// following them plays through the app's output, this one too.
    fn unfollow(&mut self, cx: &mut Context<Self>) {
        let Some(followed) = self.screen_sound().cloned() else {
            return;
        };
        let devices = AudioEngine::devices(cx);
        let theirs: Vec<String> = screens::connected(cx)
            .into_iter()
            .filter(|screen| {
                speakers(screen, devices).is_some_and(|device| device.id == followed.id)
            })
            .map(|screen| screen.name)
            .collect();
        if !theirs.is_empty() {
            Settings::update(cx, Save::Now, |settings| {
                for screen in theirs {
                    settings
                        .screen_speakers
                        .insert(screen, ScreenSpeakers::Never);
                }
            });
        }
        // Once this window is done with, to have it with the others.
        cx.defer(move |cx| {
            let windows = cx.windows().into_iter();
            for window in windows.filter_map(PlayerWindowHandle::of) {
                let _ = window.update(cx, |player_window, _, cx| {
                    let follows = player_window.screen_sound();
                    if follows.is_some_and(|device| device.id == followed.id) {
                        player_window.play_through_screen(None, cx);
                    }
                });
            }
        });
    }

    /// Output Device is sending the window to screen `id`: play through
    /// its speakers as Settings say for it; following another screen's
    /// speakers already, through the app's output where it doesn't.
    pub(in crate::player_window) fn follow_screen(&mut self, id: u32, cx: &mut Context<Self>) {
        if self.home.is_none() {
            return;
        }
        let settings = cx.global::<Settings>();
        let devices = AudioEngine::devices(cx);
        let screen = screens::connected(cx)
            .into_iter()
            .find(|screen| screen.id == id);
        let speakers = screen
            .and_then(|screen| match settings.speakers_of_screen(&screen.name) {
                ScreenSpeakers::Never => None,
                // A laptop's own too.
                ScreenSpeakers::Always => speakers(&screen, devices),
                ScreenSpeakers::Default => settings
                    .sound_follows_screen
                    .then(|| speakers_of(&screen.name, devices))
                    .flatten(),
            })
            .map(|device| AudioDevice {
                id: device.id.clone(),
                name: device.name.clone(),
            });
        if speakers.is_some() || self.screen_sound.is_some() {
            self.play_through_screen(speakers, cx);
        }
    }

    /// Note the screen the window is on as it opens and as it moves,
    /// unless Output Device sent it away, so coming back is no move. One
    /// moved to another, as dragged, plays through that screen's speakers
    /// as Settings say for it: by default, unless they say not to, when it
    /// plays through a screen's speakers now (its own, the app's output,
    /// or another's); through the app's output where it doesn't. One that
    /// opens on a screen plays as one dragged there from the app's output
    /// would, once the outputs are listed and the app's is known: as the
    /// app starts, they may not be yet.
    pub(in crate::player_window) fn note_screen(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.home.is_some() {
            return;
        }
        let Some(now) = screens::of(window, cx) else {
            return;
        };
        if self.on_screen == Some(now) {
            return;
        }
        let devices = AudioEngine::devices(cx);
        let app = app_output(cx);
        if self.on_screen.is_none() && (devices.is_empty() || app.is_none()) {
            return;
        }
        self.on_screen = Some(now);
        let settings = cx.global::<Settings>();
        let connected = screens::connected(cx);
        let screen = connected.iter().find(|screen| screen.id == now);
        let choice = screen.map(|screen| settings.speakers_of_screen(&screen.name));
        let follows = match choice.unwrap_or_default() {
            ScreenSpeakers::Never => false,
            ScreenSpeakers::Always => true,
            ScreenSpeakers::Default => {
                let playing = self
                    .screen_sound()
                    .map(|device| device.id.clone())
                    .or_else(|| app.clone());
                let from_speakers = connected.iter().any(|screen| {
                    speakers(screen, devices)
                        .is_some_and(|device| Some(&device.id) == playing.as_ref())
                });
                settings.sound_follows_screen && from_speakers
            }
        };
        let to = screen
            .filter(|_| follows)
            .and_then(|screen| speakers(screen, devices))
            .filter(|device| Some(&device.id) != app.as_ref())
            .map(|device| AudioDevice {
                id: device.id.clone(),
                name: device.name.clone(),
            });
        self.play_through_screen(to, cx);
    }

    /// Play its blocks without a device of their own through `device`, a
    /// screen's speakers, or with `None` through the app's output.
    pub(in crate::player_window) fn play_through_screen(
        &mut self,
        device: Option<AudioDevice>,
        cx: &mut Context<Self>,
    ) {
        let id = |device: Option<&AudioDevice>| device.map(|device| device.id.clone());
        if id(self.screen_sound()) == id(device.as_ref()) {
            return;
        }
        let old = self.screen_sound.take();
        self.screen_sound = device.and_then(|device| AudioEngine::lease(&device, cx));
        for block in &self.blocks {
            self.play_here(block, cx);
        }
        // Let go of once its blocks have left it.
        drop(old);
        cx.notify();
    }

    /// Have the block of `view` play into the window's mixer, unless it
    /// plays through a device of its own.
    pub(in crate::player_window) fn play_here(&self, view: &Entity<Block>, cx: &mut App) {
        if view.read(cx).sound_device().is_none() {
            let mixer = self.mixer(cx);
            let screen = self.screen_sound().cloned();
            view.update(cx, |view, _| view.play_into(mixer, None, screen));
        }
    }

    /// Stops using the audio output `id` in this window.
    ///
    /// Blocks that the user set to this output use the output of the window
    /// again. If the output is the speakers of a screen that the window uses,
    /// the window goes back to the output of the app.
    pub fn stop_using_output(&mut self, id: &str, cx: &mut Context<Self>) {
        let picked: Vec<EntityId> = self
            .blocks
            .iter()
            .filter(|block| {
                let own = block.read(cx).sound_device();
                own.is_some_and(|own| own.id == id)
            })
            .map(|block| block.entity_id())
            .collect();
        for block in picked {
            self.set_block_sound(block, None, cx);
        }
        if self.screen_sound().is_some_and(|device| device.id == id) {
            self.play_through_screen(None, cx);
        }
    }

    /// Let go of the output the block of `view` plays through of its own,
    /// as it closes.
    pub(in crate::player_window) fn let_go_of_block_sound(view: &Entity<Block>, cx: &mut App) {
        view.update(cx, |view, _| view.let_go_of_sound());
    }

    /// Let go of the outputs its blocks play through of their own as it
    /// closes, as they may be held on to past it; its own goes with it.
    pub(in crate::player_window) fn let_go_of_sound(&mut self, cx: &mut App) {
        for block in &self.blocks {
            Self::let_go_of_block_sound(block, cx);
        }
    }
}

/// The words of a name, to match by: "LG TV SSCR2" is `lg tv sscr2`.
fn words(name: &str) -> Vec<String> {
    name.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Whether `words` has `part` in it, word for word.
fn has_words(words: &[String], part: &[String]) -> bool {
    !part.is_empty() && words.windows(part.len()).any(|run| run == part)
}

/// The output the app plays through: the device it plays through, by its
/// name, as a screen's speakers are found, and so the system's default
/// too; else the one it was asked for while it isn't playing yet.
fn app_output(cx: &App) -> Option<String> {
    match AudioEngine::route(cx) {
        Some(Route::Device { playing, .. }) => {
            let devices = AudioEngine::devices(cx);
            let named = devices.iter().find(|device| device.name == playing.name);
            named.map(|device| device.id.clone())
        }
        _ => {
            let asked = cx.global::<Settings>().audio_output.device.as_ref();
            asked.map(|device| device.id.clone())
        }
    }
}

/// Returns the name of the audio output that plays through the speakers of
/// `screen`, or `None` if there is none.
///
/// This is the output with the name of the screen, or else the only output
/// with a similar name. For the screen of a laptop, it can also be the
/// speakers of the laptop.
pub fn screen_speakers(screen: &Screen, cx: &App) -> Option<String> {
    speakers(screen, AudioEngine::devices(cx)).map(|device| device.name.clone())
}

/// The output that is `screen`'s speakers: the one named after it
/// (`speakers_of`), or a laptop's own for its screen.
fn speakers<'a>(screen: &Screen, devices: &'a [DeviceInfo]) -> Option<&'a DeviceInfo> {
    speakers_of(&screen.name, devices).or_else(|| {
        screen
            .built_in
            .then(|| devices.iter().find(|device| device.built_in_speakers))
            .flatten()
    })
}

/// The output that is screen `name`'s speakers: the one named as it is,
/// or else the only one whose name has the screen's in it, or is in the
/// screen's, word for word ("LG TV" for "LG TV SSCR2", "Studio Display
/// Speakers" for "Studio Display").
fn speakers_of<'a>(name: &str, devices: &'a [DeviceInfo]) -> Option<&'a DeviceInfo> {
    let screen = words(name);
    if screen.is_empty() {
        return None;
    }
    let named = |device: &&DeviceInfo| words(&device.name) == screen;
    if let Some(device) = devices.iter().find(named) {
        return Some(device);
    }
    let mut alike = devices.iter().filter(|device| {
        let device = words(&device.name);
        has_words(&device, &screen) || has_words(&screen, &device)
    });
    match (alike.next(), alike.next()) {
        (Some(device), None) => Some(device),
        _ => None,
    }
}

#[cfg(test)]
#[path = "tests/sound.rs"]
mod tests;
