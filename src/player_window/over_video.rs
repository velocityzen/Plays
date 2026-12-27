//! The panels that the blocks of a window show over their videos.
//!
//! A window has its own set of panels, which new blocks in it start with. If
//! the set of the window changes, all its blocks change. If Settings change,
//! all windows and blocks change.
//!
//! A window can also show only its video. It then hides all panels, its
//! buttons and the toolbar. It also gets smaller by the height of the toolbar,
//! if it is not in full screen, maximized or tiled.

use gpui::{App, Context, Decorations, Pixels, Tiling, Window, size};

use crate::player_window::{PlayerWindow, PlayerWindowHandle, TOOLBAR_SPACE};
use crate::settings::{OverVideo, Panel, Settings};
use ui::theme::layout::WINDOW_MIN_SIZE;

impl PlayerWindow {
    /// Returns the panels that new blocks in this window show over their
    /// videos.
    pub fn over_video(&self) -> OverVideo {
        self.over_video
    }

    /// Returns `true` if the window shows only its video.
    pub fn video_only(&self) -> bool {
        self.video_only
    }

    /// Sets whether the window shows only its video.
    ///
    /// If possible, the window gets smaller by the height of the toolbar, and
    /// its top edge stays in place. It gets the height back when this is
    /// turned off, even if the user has resized it.
    pub fn set_video_only(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.video_only == on {
            return;
        }
        // Locked to its media, its grid stays as big.
        if TOOLBAR_SPACE > Pixels::ZERO && self.keep_grid(|this| this.video_only = on, window, cx) {
            cx.notify();
            return;
        }
        self.video_only = on;
        let now = window.bounds().size;
        let height = if on {
            self.toolbar_shed = sheddable(window);
            now.height - self.toolbar_shed
        } else {
            let shed = std::mem::take(&mut self.toolbar_shed);
            if free(window) {
                now.height + shed
            } else {
                now.height
            }
        };
        if height != now.height {
            window.resize(size(now.width, height));
        }
        cx.notify();
    }

    /// Sets whether the window and all its blocks show `panel`, as in `shown`.
    /// The other panels do not change.
    ///
    /// If `panel` is `None`, this sets all panels.
    pub fn show_panel(&mut self, panel: Option<Panel>, shown: OverVideo, cx: &mut Context<Self>) {
        self.over_video = self.over_video.with(panel, shown);
        for block in &self.blocks {
            block.update(cx, |block, cx| {
                let own = block.over_video().with(panel, shown);
                block.set_over_video(own, cx);
            });
        }
        cx.notify();
    }

    /// Sets all panels of the window and of its blocks to `shown`.
    pub fn show_over_video(&mut self, shown: OverVideo, cx: &mut Context<Self>) {
        self.show_panel(None, shown, cx);
    }

    /// Show or hide the panels `old` and `new` tell apart as `new` has
    /// them, in it and each of its blocks.
    fn follow_over_video(&mut self, old: OverVideo, new: OverVideo, cx: &mut Context<Self>) {
        self.over_video = self.over_video.follow(old, new);
        for block in &self.blocks {
            block.update(cx, |block, cx| {
                let shown = block.over_video().follow(old, new);
                block.set_over_video(shown, cx);
            });
        }
        cx.notify();
    }
}

/// Whether the window's size is its own to change: not full screen,
/// maximized or tiled.
pub(in crate::player_window) fn free(window: &Window) -> bool {
    let tiled = matches!(
        window.window_decorations(),
        Decorations::Client { tiling } if tiling != Tiling::default()
    );
    !window.is_fullscreen() && !window.is_maximized() && !tiled
}

/// How much of its height the window sheds showing its video only: the
/// toolbar's, where it's free to resize, but no more than leaves it its
/// least height.
fn sheddable(window: &Window) -> Pixels {
    if !free(window) {
        return Pixels::ZERO;
    }
    let room = window.bounds().size.height - WINDOW_MIN_SIZE.height;
    TOOLBAR_SPACE.min(room).max(Pixels::ZERO)
}

/// Applies later changes of the panels in Settings to all windows and blocks.
/// Panels that did not change in Settings stay as they are.
pub fn follow_settings(cx: &mut App) {
    let mut last = cx.global::<Settings>().over_video;
    cx.observe_global::<Settings>(move |cx| {
        let new = cx.global::<Settings>().over_video;
        let old = std::mem::replace(&mut last, new);
        if old == new {
            return;
        }
        for window in cx.windows() {
            if let Some(window) = PlayerWindowHandle::of(window) {
                window
                    .update(cx, |player_window, _, cx| {
                        player_window.follow_over_video(old, new, cx);
                    })
                    .ok();
            }
        }
    })
    .detach();
}
