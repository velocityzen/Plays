//! A player window: what it holds (`PlayerWindow`), and what draws it
//! (`PlayerWindowView`): the toolbar, and a grid with one block per open file,
//! or the empty window's ring. Each part is in its own file.

pub mod all;
mod arrangement;
mod arranging;
mod blocks;
mod command_palette;
mod empty_view;
mod fit;
mod focus;
mod grid_view;
mod inspect;
mod mouse_view;
mod naming;
mod on_top;
mod open_url_view;
mod opening;
mod over_video;
mod pairing;
mod place;
#[allow(clippy::module_inception)]
mod player_window;
mod player_window_view;
mod screen;
mod screensaver;
mod sound;
#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;
mod toolbar_view;

use anyhow::{Context as _, Result};
use gpui::{AnyWindowHandle, App, AppContext, Context, Entity, Pixels, Window, WindowHandle, px};

use crate::ui::theme::layout::TOOLBAR_HEIGHT;

pub use arrangement::Side;
pub use focus::Toward;
pub use naming::block_label_taken;
pub use on_top::float_with_players;
pub use open_url_view::bind_keys;
pub use opening::Opening;
pub use over_video::follow_settings as follow_over_video_settings;
#[cfg(test)]
pub use place::forget_settings_place;
pub use place::{note_settings_place, save_place_on_quit, save_settings_place, settings_place};
pub use player_window::{PlayerWindow, PlayerWindowEvent};
pub use player_window_view::PlayerWindowView;
pub use sound::screen_speakers;

/// A window's title, with no label and nothing open in it.
const TITLE: &str = "Plays";

/// macOS has the menu bar for what the toolbar does, so its windows show
/// just the video, with the traffic lights over it like other video players.
/// Linux has no menu bar, and the toolbar is what moves the window there
/// when it draws its own decorations.
const TOOLBAR: bool = cfg!(not(target_os = "macos"));
/// The height the toolbar takes over the blocks, out of full screen. The
/// line under it is inside its height, as gpui sizes boxes with their
/// borders.
pub const TOOLBAR_SPACE: Pixels = if TOOLBAR { TOOLBAR_HEIGHT } else { px(0.) };

/// The height the toolbar takes over the blocks in `window`: none in full
/// screen, where it shows over them.
pub fn toolbar_space(window: &Window) -> Pixels {
    if window.is_fullscreen() {
        px(0.)
    } else {
        TOOLBAR_SPACE
    }
}
/// The area under the toolbar, which files are dropped on.
const CONTENT_GROUP: &str = "content";

/// A player window, which a `PlayerWindowView` draws: what reaches what it
/// holds, its `PlayerWindow`, as a `WindowHandle` reaches its root view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlayerWindowHandle(WindowHandle<PlayerWindowView>);

impl PlayerWindowHandle {
    /// `window`, if it's a player window.
    pub fn of(window: AnyWindowHandle) -> Option<Self> {
        window.downcast::<PlayerWindowView>().map(Self)
    }

    /// What draws it, which tests look into.
    #[cfg(test)]
    pub fn view(&self) -> WindowHandle<PlayerWindowView> {
        self.0
    }

    /// What it holds; fails once it's closed.
    pub fn entity<C: AppContext>(&self, cx: &C) -> Result<Entity<PlayerWindow>> {
        self.0.read_with(cx, |view, _| view.player_window.clone())
    }

    /// Read what it holds; fails once it's closed.
    pub fn read<'a>(&self, cx: &'a App) -> Result<&'a PlayerWindow> {
        Ok(self.0.read(cx)?.player_window.read(cx))
    }

    /// Read what it holds with `read`; fails once it's closed.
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

    /// Update what it holds with `update`, given its window; fails once
    /// it's closed. What draws it isn't updated meanwhile, so it may be
    /// read.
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
