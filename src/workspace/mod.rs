//! A player window: what it holds (`Workspace`), and what draws it
//! (`WorkspaceView`): the toolbar, and a grid with one block per open file,
//! or the empty window's ring. Each part is in its own file.

pub mod all;
mod blocks;
mod command_palette;
mod display;
mod empty_view;
mod fit;
mod focus;
mod grid_view;
mod inspect;
mod mouse_view;
mod naming;
mod on_top;
mod opening;
mod over_video;
mod pairing;
mod place;
mod screensaver;
mod sound;
#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;
mod toolbar_view;
#[allow(clippy::module_inception)]
mod workspace;
mod workspace_view;

use anyhow::{Context as _, Result};
use gpui::{AnyWindowHandle, App, AppContext, Context, Entity, Pixels, Window, WindowHandle, px};

use crate::ui::theme::layout::TOOLBAR_HEIGHT;

pub use focus::Toward;
pub use naming::block_label_taken;
pub use on_top::float_with_players;
pub use opening::Opening;
pub use over_video::follow_settings as follow_over_video_settings;
#[cfg(test)]
pub use place::forget_settings_place;
pub use place::{note_settings_place, save_place_on_quit, save_settings_place, settings_place};
pub use sound::display_speakers;
pub use workspace::{Workspace, WorkspaceEvent};
pub use workspace_view::WorkspaceView;

/// A window's title, until it's given a label.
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

/// A player window, which a `WorkspaceView` draws: what reaches what it
/// holds, its `Workspace`, as a `WindowHandle` reaches its root view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WorkspaceHandle(WindowHandle<WorkspaceView>);

impl WorkspaceHandle {
    /// `window`, if it's a player window.
    pub fn of(window: AnyWindowHandle) -> Option<Self> {
        window.downcast::<WorkspaceView>().map(Self)
    }

    /// What draws it, which tests look into.
    #[cfg(test)]
    pub fn view(&self) -> WindowHandle<WorkspaceView> {
        self.0
    }

    /// What it holds; fails once it's closed.
    pub fn entity<C: AppContext>(&self, cx: &C) -> Result<Entity<Workspace>> {
        self.0.read_with(cx, |view, _| view.workspace.clone())
    }

    /// Read what it holds; fails once it's closed.
    pub fn read<'a>(&self, cx: &'a App) -> Result<&'a Workspace> {
        Ok(self.0.read(cx)?.workspace.read(cx))
    }

    /// Read what it holds with `read`; fails once it's closed.
    pub fn read_with<C: AppContext, R>(
        &self,
        cx: &C,
        read: impl FnOnce(&Workspace, &App) -> R,
    ) -> Result<R> {
        self.0
            .read_with(cx, |view, cx| read(view.workspace.read(cx), cx))
    }

    /// Update what it holds with `update`, given its window; fails once
    /// it's closed. What draws it isn't updated meanwhile, so it may be
    /// read.
    pub fn update<C: AppContext, R>(
        &self,
        cx: &mut C,
        update: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R,
    ) -> Result<R> {
        cx.update_window(self.0.into(), |root, window, cx| {
            let view = root
                .downcast::<WorkspaceView>()
                .ok()
                .context("not a player window")?;
            let workspace = view.read(cx).workspace.clone();
            Ok(workspace.update(cx, |workspace, cx| update(workspace, window, cx)))
        })?
    }
}

impl std::ops::Deref for WorkspaceHandle {
    type Target = AnyWindowHandle;

    fn deref(&self) -> &AnyWindowHandle {
        &self.0
    }
}

impl From<WindowHandle<WorkspaceView>> for WorkspaceHandle {
    fn from(window: WindowHandle<WorkspaceView>) -> Self {
        Self(window)
    }
}

impl From<WorkspaceHandle> for AnyWindowHandle {
    fn from(window: WorkspaceHandle) -> Self {
        window.0.into()
    }
}
