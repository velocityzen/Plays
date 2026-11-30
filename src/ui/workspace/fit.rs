//! Sizing a window to the videos opened in it: each at its own size, in the
//! grid's rows, but no bigger than the screen. As files open, however long
//! that takes (a network drive can take a while), and not if the window
//! was resized meanwhile; after that the window is the user's to size, or
//! to have sized so again with Video → Match Video Size.

use std::time::Instant;

use gpui::prelude::*;
use gpui::{App, Context, EntityId, Pixels, Size, Window, px, size};

use super::{TOOLBAR_SPACE, Workspace};
use crate::settings::Settings;
use crate::ui::player::PlayerView;
use crate::ui::theme::layout::{AUDIO_WINDOW_SIZE, BLOCK_GAP, SCREEN_MARGIN, WINDOW_MIN_SIZE};
use crate::ui::theme::motion::{FIT_POLL, FIT_WAIT};

// objc's message macros test a `cargo-clippy` feature this crate doesn't have.
#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
#[path = "fit+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "fit+linux.rs"]
mod os;

/// Who has the window sized for its videos.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sizing {
    /// Files opening into it, which leave a window the user zoomed be.
    Opening,
    /// The user, with Video → Match Video Size: zoomed or not.
    Asked,
}

/// Whether the window may be sized for its videos: never in full screen,
/// and zoomed only when asked to.
fn may_size(sizing: Sizing, full_screen: bool, zoomed: bool) -> bool {
    !full_screen && (sizing == Sizing::Asked || !zoomed)
}

/// Files opened into a window whose sizes it waits for.
pub(super) struct Fitting {
    /// Their blocks.
    opened: Vec<EntityId>,
    /// When the last of them was opened.
    started: Instant,
}

impl Workspace {
    /// Once the blocks just `opened` know how big their videos are (or have
    /// failed, or `FIT_WAIT` has passed), size the window for every block,
    /// unless it was resized meanwhile. Files opened while it waits are
    /// waited for too.
    pub(super) fn fit_when_known(&mut self, opened: Vec<EntityId>, cx: &mut Context<Self>) {
        if let Some(fitting) = &mut self.fitting {
            fitting.opened.extend(opened);
            fitting.started = Instant::now();
            return;
        }
        self.fitting = Some(Fitting {
            opened,
            started: Instant::now(),
        });
        let window = self.window;
        cx.spawn(async move |this, cx| {
            let Ok(size_at_open) = cx.update_window(window, |_, window, _| window.bounds().size)
            else {
                return;
            };
            loop {
                cx.background_executor().timer(FIT_POLL).await;
                let done = cx.update_window(window, |_, window, cx| {
                    this.update(cx, |this, cx| {
                        if !this.sizes_known(cx) {
                            return false;
                        }
                        this.fitting = None;
                        let size = window.bounds().size;
                        let resized = (size.width - size_at_open.width).abs() > px(1.)
                            || (size.height - size_at_open.height).abs() > px(1.);
                        if resized {
                            log::debug!("not sizing the window for its videos: it was resized");
                        } else {
                            this.fit_window(window, Sizing::Opening, cx);
                        }
                        true
                    })
                });
                if !matches!(done, Ok(Ok(false))) {
                    return;
                }
            }
        })
        .detach();
    }

    /// The files waited for know how big their videos are, or have failed,
    /// or have had `FIT_WAIT` to.
    fn sizes_known(&self, cx: &App) -> bool {
        let Some(fitting) = &self.fitting else {
            return true;
        };
        fitting.started.elapsed() >= FIT_WAIT
            || self
                .blocks
                .iter()
                .filter(|block| fitting.opened.contains(&block.view.entity_id()))
                .all(|block| {
                    let player = block.view.read(cx).player();
                    player.is_known() || player.error().is_some()
                })
    }

    /// Size the window for its videos now, as far as their sizes are
    /// known, as Video → Match Video Size does. Zoomed too, but not in full
    /// screen.
    pub fn match_video_size(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fit_window(window, Sizing::Asked, cx);
    }

    /// Size the window so every block shows its video at its own size, or
    /// as near as the screen allows, if `sizing` may.
    fn fit_window(&mut self, window: &mut Window, sizing: Sizing, cx: &mut Context<Self>) {
        let may = may_size(sizing, window.is_fullscreen(), window.is_maximized());
        if !may || self.blocks.is_empty() {
            return;
        }
        let count = self.blocks.len();
        let columns = cx.global::<Settings>().columns_for(count).clamp(1, count);
        let cells: Vec<_> = self
            .blocks
            .iter()
            .filter_map(|block| shown_size(block.view.read(cx)))
            .collect();
        let room = screen::room(window, cx);
        let room = size(room.width, room.height - TOOLBAR_SPACE);
        let Some(grid) = grid_size(&cells, count, columns, room) else {
            return;
        };
        let content = size(
            grid.width.max(WINDOW_MIN_SIZE.width),
            (grid.height + TOOLBAR_SPACE).max(WINDOW_MIN_SIZE.height),
        );
        log::debug!("sizing the window for its videos: {content:?}");
        screen::set_content_size(window, content, cx);
    }
}

/// How big a block's video shows, turned and adjusted, at a point a pixel;
/// an audio file's block takes the size its own window would have.
fn shown_size(view: &PlayerView) -> Option<Size<Pixels>> {
    if let Some(framing) = view.framing() {
        let (width, height) = framing.size;
        return Some(size(px(width), px(height)));
    }
    let info = view.player().info()?;
    (!info.has_video).then_some(AUDIO_WINDOW_SIZE)
}

/// The grid for `count` blocks in `columns` columns, whose cells all fit the
/// biggest of `cells` (the sizes known), scaled down evenly to fit `room`.
/// `None` if no size is known.
fn grid_size(
    cells: &[Size<Pixels>],
    count: usize,
    columns: usize,
    room: Size<Pixels>,
) -> Option<Size<Pixels>> {
    let cell = cells.iter().copied().reduce(|a, b| a.max(&b))?;
    let columns = columns.clamp(1, count.max(1));
    let rows = count.max(1).div_ceil(columns);
    let gaps = size(
        BLOCK_GAP * (columns - 1) as f32,
        BLOCK_GAP * (rows - 1) as f32,
    );
    let full = size(cell.width * columns as f32, cell.height * rows as f32);
    let scale = ((room.width - gaps.width) / full.width)
        .min((room.height - gaps.height) / full.height)
        .clamp(0., 1.);
    Some(size(
        (full.width * scale + gaps.width).round(),
        (full.height * scale + gaps.height).round(),
    ))
}

/// The screen the window is on, and putting the window on it.
mod screen {
    use gpui::{App, Pixels, Size, Window, size};

    use super::SCREEN_MARGIN;
    use crate::ui::frame;

    /// The most a window's content can be on its screen.
    pub fn room(window: &Window, cx: &App) -> Size<Pixels> {
        if let Some(room) = super::os::room(window) {
            return room;
        }
        let display = window
            .display(cx)
            .map_or_else(|| window.bounds().size, |display| display.bounds().size);
        // Room for the panels and docks a desktop has.
        size(
            display.width - SCREEN_MARGIN.width,
            display.height - SCREEN_MARGIN.height,
        )
    }

    /// Resize the window's content, keeping it where it was as far as the
    /// screen allows, once the update this is called in is over: the
    /// window with its frame's margins, where the app draws one.
    pub fn set_content_size(window: &mut Window, content: Size<Pixels>, cx: &App) {
        if super::os::set_content_size(window, content, cx) {
            return;
        }
        window.resize(frame::around(content, window.window_decorations()));
    }
}

#[cfg(test)]
#[path = "tests/fit.rs"]
mod tests;
