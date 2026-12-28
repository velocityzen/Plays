//! A window that holds players.
//!
//! [`PlayerWindow`] is the state of a window: its blocks, their arrangement,
//! its place and its sound. A block is one player in a window.
//! [`PlayerWindowView`] draws the window: the toolbar, and a grid with one
//! block for each open file. An empty window shows the logo of the app and the
//! buttons that open media.

mod arrangement;
mod empty_view;
mod float;
mod floating_view;
mod grid_view;
mod lock;
mod mouse_view;
#[allow(clippy::module_inception)]
mod player_window;
mod player_window_view;
mod saved_arrangement;
mod screensaver;
mod sheets_view;
#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;
mod toolbar_view;

use anyhow::{Context as _, Result};
use gpui::{AnyWindowHandle, App, AppContext, Context, Entity, Pixels, Window, WindowHandle, px};

use ui::theme::layout::TOOLBAR_HEIGHT;

pub use arrangement::Side;
pub use float::Frame;
pub use focus::Toward;
pub use naming::{block_label_taken, parse_label};
pub use on_top::float_with_players;
pub use opening::{Opening, expanded};
pub use over_video::follow_settings as follow_over_video_settings;
pub use place::{Place, save_place_on_quit};
pub use player_window::all;
pub use player_window::saved::SavedWindow;
pub use player_window::{Ask, PlayerWindow, PlayerWindowEvent};
use player_window::{
    blocks, fit, floating, focus, naming, on_top, opening, over_video, pairing, place, sound,
};
pub use player_window_view::PlayerWindowView;
pub use sound::screen_speakers;

/// A window's title, with no label and nothing open in it.
const TITLE: &str = "Plays";

/// macOS has the menu bar for what the toolbar does, so its windows show
/// just the video, with the traffic lights over it like other video players.
/// Linux has no menu bar, and the toolbar is what moves the window there
/// when it draws its own decorations.
const TOOLBAR: bool = cfg!(not(target_os = "macos"));
/// The height of the toolbar above the blocks, if the window is not in full
/// screen.
///
/// It includes the line under the toolbar, because gpui includes borders in
/// the size of an element. It is 0 on macOS, where windows have no toolbar.
pub const TOOLBAR_SPACE: Pixels = if TOOLBAR { TOOLBAR_HEIGHT } else { px(0.) };

/// Returns the height that the toolbar takes above the blocks in `window`.
///
/// This is 0 in full screen, where the toolbar shows over the blocks.
pub fn toolbar_space(window: &Window) -> Pixels {
    if window.is_fullscreen() {
        px(0.)
    } else {
        TOOLBAR_SPACE
    }
}
/// The area under the toolbar, which files are dropped on.
const CONTENT_GROUP: &str = "content";

/// A handle to a player window, which gives access to its [`PlayerWindow`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlayerWindowHandle(WindowHandle<PlayerWindowView>);

impl PlayerWindowHandle {
    /// Returns the handle of `window`, or `None` if it is not a player window.
    pub fn of(window: AnyWindowHandle) -> Option<Self> {
        window.downcast::<PlayerWindowView>().map(Self)
    }

    /// Returns the handle of the view that draws the window.
    #[cfg(test)]
    pub fn view(&self) -> WindowHandle<PlayerWindowView> {
        self.0
    }

    /// Returns the state of the window. Fails if the window is closed.
    pub fn entity<C: AppContext>(&self, cx: &C) -> Result<Entity<PlayerWindow>> {
        self.0.read_with(cx, |view, _| view.player_window.clone())
    }

    /// Returns a reference to the state of the window. Fails if the window is
    /// closed.
    pub fn read<'a>(&self, cx: &'a App) -> Result<&'a PlayerWindow> {
        Ok(self.0.read(cx)?.player_window.read(cx))
    }

    /// Calls `read` with the state of the window, and returns its result.
    /// Fails if the window is closed.
    pub fn read_with<C: AppContext, R>(
        &self,
        cx: &C,
        read: impl FnOnce(&PlayerWindow, &App) -> R,
    ) -> Result<R> {
        self.0
            .read_with(cx, |view, cx| read(view.player_window.read(cx), cx))
    }

    /// Update what draws it with `update`, given its window; fails once
    /// it's closed.
    fn update_view<C: AppContext, R>(
        &self,
        cx: &mut C,
        update: impl FnOnce(&mut PlayerWindowView, &mut Window, &mut Context<PlayerWindowView>) -> R,
    ) -> Result<R> {
        self.0.update(cx, update)
    }

    /// Calls `update` with the state of the window, and returns its result.
    /// Fails if the window is closed.
    ///
    /// The view of the window is not borrowed during the call, so `update` can
    /// read it.
    pub fn update<C: AppContext, R>(
        &self,
        cx: &mut C,
        update: impl FnOnce(&mut PlayerWindow, &mut Window, &mut Context<PlayerWindow>) -> R,
    ) -> Result<R> {
        cx.update_window(self.0.into(), |root, window, cx| {
            let view = root
                .downcast::<PlayerWindowView>()
                .ok()
                .context("not a player window")?;
            let player_window = view.read(cx).player_window.clone();
            Ok(player_window.update(cx, |player_window, cx| update(player_window, window, cx)))
        })?
    }
}

impl std::ops::Deref for PlayerWindowHandle {
    type Target = AnyWindowHandle;

    fn deref(&self) -> &AnyWindowHandle {
        &self.0
    }
}

impl From<WindowHandle<PlayerWindowView>> for PlayerWindowHandle {
    fn from(window: WindowHandle<PlayerWindowView>) -> Self {
        Self(window)
    }
}

impl From<PlayerWindowHandle> for AnyWindowHandle {
    fn from(window: PlayerWindowHandle) -> Self {
        window.0.into()
    }
}
