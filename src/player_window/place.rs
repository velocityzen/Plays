//! The places of windows on the screens.
//!
//! The first window of a launch opens where the last window was closed, on the
//! same screen and in the same size. A screen is identified by its id, or by
//! its name if the system gave it a new id.
//!
//! The command Output Device can put a window in full screen on another
//! screen. When that window leaves full screen, it goes back to its old place,
//! if the screen is still there. On Wayland, the system chooses the places of
//! windows itself.

use std::fs;

use anyhow::Result;
use gpui::{App, Bounds, Context, DisplayId, Global, Pixels, Window, point, px, size};
use serde::{Deserialize, Serialize};

use crate::files::{self, Folder};
use crate::player_window::{PlayerWindow, PlayerWindowHandle};
use crate::screens::{self, Screen};
use ui::theme::layout::WINDOW_SIZE;

/// The place of a window: its screen, and its bounds in the coordinates of
/// [`Screen::bounds`].
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Place {
    /// The id of the screen in gpui. On macOS, this is the
    /// `CGDirectDisplayID`.
    pub screen: u32,
    /// The name of the screen, which identifies it if its id has changed.
    #[serde(default)]
    pub name: Option<String>,
    /// The left edge of the window.
    pub x: f32,
    /// The top edge of the window.
    pub y: f32,
    /// The width of the window.
    pub width: f32,
    /// The height of the window.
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

    /// Returns the bounds of the window, in the coordinates of
    /// [`Screen::bounds`].
    pub fn bounds(&self) -> Bounds<Pixels> {
        Bounds::new(
            point(px(self.x), px(self.y)),
            size(px(self.width), px(self.height)),
        )
    }

    /// Where a window opens at this place: on its screen, or the one with
    /// its name, as much of it as fits; `None` with that screen gone.
    pub(crate) fn on_its_screen(&self, cx: &App) -> Option<(DisplayId, Bounds<Pixels>)> {
        let id = self.find_screen(&screens::list(cx))?;
        let screen = cx
            .displays()
            .into_iter()
            .find(|screen| u32::from(screen.id()) == id)?;
        let bounds = screens::inside(self.bounds(), screen.bounds());
        Some((screen.id(), bounds))
    }

    /// Returns the id of the screen in `connected` on which the window was.
    ///
    /// This is the screen with the same id, or else the only screen with the
    /// same name. Returns `None` if there is none.
    pub fn find_screen(&self, connected: &[Screen]) -> Option<u32> {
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
pub(in crate::player_window) struct Home {
    place: Place,
    /// It has been full screen there since, so leaving full screen is the
    /// way back.
    pub(in crate::player_window) shown: bool,
}

/// The place of Plays' window in front, or of the last one closed: where
/// the next launch opens its first window.
#[derive(Default)]
struct LastPlace(Option<Place>);
impl Global for LastPlace {}

/// The file the player window's last place is saved in.
const PLAYER_FILE: &str = "window.json";

impl Place {
    /// The place saved in `file`, in the app's folder (none in tests and
    /// smoke runs, as with the settings, unless a test gives one).
    pub(crate) fn load(file: &str, cx: &App) -> Option<Self> {
        let path = Folder::of(cx).file(file)?;
        let text = fs::read_to_string(&path).ok()?;
        serde_json::from_str(&text)
            .inspect_err(|err| log::warn!("ignoring {}: {err}", path.display()))
            .ok()
    }

    /// Save it in `file`, soon, off the UI thread, as a window closes.
    pub(crate) fn save(&self, file: &str, cx: &mut App) {
        let Some(path) = Folder::of(cx).file(file) else {
            return;
        };
        match serde_json::to_vec_pretty(self) {
            Ok(text) => files::write_soon(path, text, cx),
            Err(err) => log::warn!("could not save {}: {err}", path.display()),
        }
    }

    /// It with its screen's name, to know the screen by when the system
    /// numbers it anew: as last looked at (`screens::connected`), as
    /// asking the system on every move is slow on X11.
    pub(crate) fn named(self, cx: &App) -> Self {
        let name = screens::connected(cx)
            .into_iter()
            .find(|screen| screen.id == self.screen)
            .map(|screen| screen.name);
        Self { name, ..self }
    }
}

/// Keep `place` as the last, with its screen's name, and save it.
fn keep(place: Place, cx: &mut App) {
    let place = place.named(cx);
    place.save(PLAYER_FILE, cx);
    cx.set_global(LastPlace(Some(place)));
}

/// Saves the last place of a window when the app quits.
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
    /// Opens the first window of a launch, where the last window was closed.
    ///
    /// If there is no saved place, the window opens like any new window. If
    /// the screen is gone, it opens on the current screen in its old size.
    pub fn open_first_window(cx: &mut App) -> Result<PlayerWindowHandle> {
        Self::open_window_where(Place::load(PLAYER_FILE, cx), cx)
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
    pub(in crate::player_window) fn note_place(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.home.is_some() {
            return;
        }
        self.place = Place::of(window, cx);
        if window.is_window_active() {
            cx.set_global(LastPlace(self.place.clone()));
        }
    }

    /// The window closed: the next launch opens where it was.
    pub(in crate::player_window) fn closed(&mut self, cx: &mut App) {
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
    pub(in crate::player_window) fn leave_home(&mut self) {
        if self.home.is_none() {
            self.home = self.place.clone().map(|place| Home {
                place,
                shown: false,
            });
        }
    }

    /// Where the next launch would open its first window.
    #[cfg(test)]
    pub(in crate::player_window) fn last_place(cx: &App) -> Option<Place> {
        cx.try_global::<LastPlace>().and_then(|last| last.0.clone())
    }

    /// Whether the window is away full screen on another screen.
    #[cfg(test)]
    pub(in crate::player_window) fn is_away(&self) -> bool {
        self.home.is_some()
    }

    /// Follow the window in and out of full screen once Output Device moved
    /// it: in full screen, it has been shown there; moved again, it hasn't
    /// yet; out of full screen after it was, it goes back where it was, on
    /// its screen or one of its name, as much of it as fits, and its sound
    /// to what it played through before. With that screen gone, it stays
    /// where the system put it. Runs on every render and tick, after
    /// `finish_moving`.
    pub(in crate::player_window) fn come_home(
        &mut self,
        window: &mut Window,
        moved: bool,
        cx: &mut Context<Self>,
    ) {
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
                .find_screen(&screens::list(cx))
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
