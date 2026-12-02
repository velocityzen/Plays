//! Where windows are: the first window of a launch opens where the last
//! one closed was, on its screen and at its size, and Settings where it
//! was last, this launch or one before; a screen the system numbered anew
//! is known by its name. A window Output Device put full screen on another
//! screen comes back where it was once out of full screen, unless its
//! screen has gone. Wayland places windows itself, whatever is asked.

use std::fs;

use anyhow::Result;
use gpui::{App, Bounds, Context, DisplayId, Global, Pixels, Window, point, px, size};
use serde::{Deserialize, Serialize};

use super::{PlayerWindow, PlayerWindowHandle};
use crate::files::{self, Folder};
use crate::screens::{self, Screen};
use crate::ui::theme::layout::WINDOW_SIZE;

/// Where a window was: its screen, and its bounds there.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Place {
    /// The screen's id, as gpui has it: on macOS, its `CGDirectDisplayID`.
    /// Saved as `display` by Plays 0.3 and before.
    #[serde(alias = "display")]
    pub screen: u32,
    /// The screen's name, to know it by when its id has changed.
    #[serde(default)]
    pub name: Option<String>,
    /// The window's bounds, relative to the screen.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Place {
    /// Where `window` is, out of full screen.
    pub(crate) fn of(window: &Window, cx: &App) -> Option<Self> {
        let screen = screens::of(window, cx)?;
        let bounds = window.window_bounds().get_bounds();
        Some(Self {
            screen,
            name: None,
            x: bounds.origin.x.into(),
            y: bounds.origin.y.into(),
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
        })
    }

    pub fn bounds(&self) -> Bounds<Pixels> {
        Bounds::new(
            point(px(self.x), px(self.y)),
            size(px(self.width), px(self.height)),
        )
    }

    /// Where a window opens at this place: on its screen, or the one with
    /// its name, as much of it as fits; `None` with that screen gone.
    pub(crate) fn on_its_screen(&self, cx: &App) -> Option<(DisplayId, Bounds<Pixels>)> {
        let id = self.find(&screens::list(cx))?;
        let screen = cx
            .displays()
            .into_iter()
            .find(|screen| u32::from(screen.id()) == id)?;
        let bounds = screens::inside(self.bounds(), screen.bounds());
        Some((screen.id(), bounds))
    }

    /// Its screen among those connected: the one with its id, or else the
    /// only one with its name.
    pub fn find(&self, connected: &[Screen]) -> Option<u32> {
        if connected.iter().any(|screen| screen.id == self.screen) {
            return Some(self.screen);
        }
        let name = self.name.as_deref()?;
        let mut named = connected.iter().filter(|screen| screen.name == name);
        match (named.next(), named.next()) {
            (Some(screen), None) => Some(screen.id),
            _ => None,
        }
    }
}

/// Where a window was before Output Device put it full screen on another
/// screen.
pub(super) struct Home {
    place: Place,
    /// It has been full screen there since, so leaving full screen is the
    /// way back.
    pub(super) shown: bool,
}

/// The place of Plays' window in front, or of the last one closed: where
/// the next launch opens its first window.
#[derive(Default)]
struct LastPlace(Option<Place>);
impl Global for LastPlace {}

/// The file the player window's last place is saved in.
const PLAYER_FILE: &str = "window.json";
/// The file Settings' place is saved in.
const SETTINGS_FILE: &str = "settings-window.json";

/// Where Settings was last, this launch or one before: where it opens
/// next. Read from its file the first time it's asked for.
struct SettingsPlace(Option<Place>);
impl Global for SettingsPlace {}

/// The place saved in `file`, in the app's folder (none in tests and smoke
/// runs, as with the settings, unless a test gives one).
fn load(file: &str, cx: &App) -> Option<Place> {
    let path = Folder::of(cx).file(file)?;
    let text = fs::read_to_string(&path).ok()?;
    serde_json::from_str(&text)
        .inspect_err(|err| log::warn!("ignoring {}: {err}", path.display()))
        .ok()
}

fn save(file: &str, place: &Place, cx: &App) {
    let Some(path) = Folder::of(cx).file(file) else {
        return;
    };
    let result = serde_json::to_vec_pretty(place)
        .map_err(std::io::Error::other)
        .and_then(|text| files::write_whole(&path, &text));
    if let Err(err) = result {
        log::warn!("could not save {}: {err}", path.display());
    }
}

/// `place` with its screen's name, to know the screen by when the
/// system numbers it anew: as last looked at (`screens::connected`), as
/// asking the system on every move is slow on X11.
fn named(place: Place, cx: &App) -> Place {
    let name = screens::connected(cx)
        .into_iter()
        .find(|screen| screen.id == place.screen)
        .map(|screen| screen.name);
    Place { name, ..place }
}

/// Keep `place` as the last, with its screen's name, and save it.
fn keep(place: Place, cx: &mut App) {
    let place = named(place, cx);
    save(PLAYER_FILE, &place, cx);
    cx.set_global(LastPlace(Some(place)));
}

/// Where Settings opens: where it was last, if it has been open before.
pub fn settings_place(cx: &mut App) -> Option<Place> {
    if !cx.has_global::<SettingsPlace>() {
        let saved = load(SETTINGS_FILE, cx);
        cx.set_global(SettingsPlace(saved));
    }
    cx.global::<SettingsPlace>().0.clone()
}

/// Note where the Settings `window` is, for it to open there next.
pub fn note_settings_place(window: &Window, cx: &mut App) {
    if let Some(place) = Place::of(window, cx) {
        let place = named(place, cx);
        cx.set_global(SettingsPlace(Some(place)));
    }
}

/// Save where Settings was last, for the next launch: as it closes.
pub fn save_settings_place(cx: &App) {
    if let Some(place) = cx
        .try_global::<SettingsPlace>()
        .and_then(|kept| kept.0.as_ref())
    {
        save(SETTINGS_FILE, place, cx);
    }
}

/// Forget where Settings was this launch, as the next launch starts: it
/// reads its file again.
#[cfg(test)]
pub fn forget_settings_place(cx: &mut App) {
    if cx.has_global::<SettingsPlace>() {
        cx.remove_global::<SettingsPlace>();
    }
}

/// Save the last place as the app quits. (Settings saves its own as its
/// window closes, which quitting does too.)
pub fn save_place_on_quit(cx: &mut App) {
    cx.on_app_quit(|cx| {
        if let Some(place) = cx.try_global::<LastPlace>().and_then(|last| last.0.clone()) {
            keep(place, cx);
        }
        async {}
    })
    .detach();
}

impl PlayerWindow {
    /// Open the first window of a launch where the last one closed was
    /// (`load`), or as a new window opens when there's none or its screen
    /// is gone, at its size.
    pub fn open_first_window(cx: &mut App) -> Result<PlayerWindowHandle> {
        Self::open_window_where(load(PLAYER_FILE, cx), cx)
    }

    /// Open a window at `place`, on its screen and as much of it as fits;
    /// centered on the screen in use, at its size, when its screen is
    /// gone; or as a new window opens, without one.
    pub(crate) fn open_window_where(
        place: Option<Place>,
        cx: &mut App,
    ) -> Result<PlayerWindowHandle> {
        let Some(place) = place else {
            return Self::open_window(WINDOW_SIZE, cx);
        };
        match place.on_its_screen(cx) {
            Some((screen, bounds)) => Self::open_window_at(Some(screen), bounds, cx),
            None => Self::open_window(place.bounds().size, cx),
        }
    }

    /// Note where the window is, unless it is away full screen on another
    /// screen; while it is in front, that is where the next launch opens.
    pub(super) fn note_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.home.is_some() {
            return;
        }
        self.place = Place::of(window, cx);
        if window.is_window_active() {
            cx.set_global(LastPlace(self.place.clone()));
        }
    }

    /// The window closed: the next launch opens where it was.
    pub(super) fn closed(&mut self, cx: &mut App) {
        let place = self
            .home
            .take()
            .map(|home| home.place)
            .or(self.place.take());
        if let Some(place) = place {
            keep(place, cx);
        }
    }

    /// Output Device is moving the window to another screen: remember
    /// where it was, unless it is away already.
    pub(super) fn leave_home(&mut self) {
        if self.home.is_none() {
            self.home = self.place.clone().map(|place| Home {
                place,
                shown: false,
            });
        }
    }

    /// Where the next launch would open its first window.
    #[cfg(test)]
    pub(super) fn last_place(cx: &App) -> Option<Place> {
        cx.try_global::<LastPlace>().and_then(|last| last.0.clone())
    }

    /// Whether the window is away full screen on another screen.
    #[cfg(test)]
    pub(super) fn is_away(&self) -> bool {
        self.home.is_some()
    }

    /// Follow the window in and out of full screen once Output Device moved
    /// it: in full screen, it has been shown there; moved again, it hasn't
    /// yet; out of full screen after it was, it goes back where it was, on
    /// its screen or one of its name, as much of it as fits, and its sound
    /// to what it played through before. With that screen gone, it stays
    /// where the system put it. Runs on every render and tick, after
    /// `finish_moving`.
    pub(super) fn come_home(&mut self, window: &mut Window, moved: bool, cx: &mut Context<Self>) {
        let Some(home) = &mut self.home else {
            return;
        };
        if window.is_fullscreen() {
            home.shown = true;
        } else if moved {
            home.shown = false;
        } else if home.shown {
            let Some(Home { place, .. }) = self.home.take() else {
                return;
            };
            self.play_through_screen(None, cx);
            let screen = place
                .find(&screens::list(cx))
                .and_then(|id| cx.find_display(screens::find(id, cx)?));
            if let Some(screen) = screen {
                let id = u32::from(screen.id());
                screens::put(
                    window,
                    id,
                    screens::inside(place.bounds(), screen.bounds()),
                    cx,
                );
                self.place = Some(Place {
                    screen: id,
                    ..place
                });
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/place.rs"]
mod tests;
