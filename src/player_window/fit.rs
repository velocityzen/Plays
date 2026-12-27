//! Fits the size of a window to its videos.
//!
//! When files open in a window, it gets the size at which each video shows in
//! its original size. It is never larger than the screen. The calculation uses
//! the rows of the grid, or the arrangement that the user made. If the window
//! is locked to the shape of its media, the `locking` module calculates the
//! size.
//!
//! The size of a video is known only after its file has opened, which can take
//! a while on a network drive. If the user resizes the window before that, it
//! keeps its size. Later, the user can fit the window again with Video → Match
//! Video Size.

use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{App, Context, EntityId, Pixels, Size, Window, px, size};

use crate::block::Block;
use crate::player_window::arrangement::{Axis, Node};
use crate::player_window::{PlayerWindow, TOOLBAR_SPACE};
use crate::settings::Settings;
use ui::theme::layout::{AUDIO_WINDOW_SIZE, BLOCK_GAP, SCREEN_MARGIN, WINDOW_MIN_SIZE};

/// How long files just opened get to say how big their videos are (from a
/// network drive, it can take a while) before their window is sized for the
/// ones that have, and how often it looks.
const FIT_WAIT: Duration = Duration::from_secs(30);
pub(in crate::player_window) const FIT_POLL: Duration = Duration::from_millis(50);

#[cfg(target_os = "macos")]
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
pub(in crate::player_window) struct Fitting {
    /// Their blocks.
    opened: Vec<EntityId>,
    /// When the last of them was opened.
    started: Instant,
}

impl PlayerWindow {
    /// Once the blocks just `opened` know how big their videos are (or have
    /// failed, or `FIT_WAIT` has passed), size the window for every block,
    /// unless it was resized meanwhile. Files opened while it waits are
    /// waited for too.
    pub(in crate::player_window) fn fit_when_known(
        &mut self,
        opened: Vec<EntityId>,
        cx: &mut Context<Self>,
    ) {
        if let Some(fitting) = &mut self.fitting {
            fitting.opened.extend(opened);
            fitting.started = ui::now(cx);
            return;
        }
        self.fitting = Some(Fitting {
            opened,
            started: ui::now(cx),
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
                        // Locked to its media, it keeps their shape from
                        // now on.
                        this.follow_lock(window, cx);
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
        ui::now(cx).saturating_duration_since(fitting.started) >= FIT_WAIT
            || self
                .blocks
                .iter()
                .filter(|block| fitting.opened.contains(&block.entity_id()))
                .all(|block| {
                    let player = block.read(cx).player();
                    player.is_known() || player.error().is_some()
                })
    }

    /// Fits the size of the window to its videos now, as the menu item Video →
    /// Match Video Size does.
    ///
    /// This also works if the window is zoomed, but not in full screen. Videos
    /// whose size is not known yet are ignored.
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
        if self.fit_locked(window, cx) {
            return;
        }
        // Those that float are over the others, which have the room.
        let blocks: Vec<_> = (self.blocks.iter())
            .filter(|block| !self.floats(block.entity_id()))
            .collect();
        let count = blocks.len();
        let columns = cx.global::<Settings>().columns_for(count).clamp(1, count);
        let cells: Vec<_> = blocks
            .iter()
            .filter_map(|block| shown_size(block.read(cx)))
            .collect();
        let room = screen::room(window, cx);
        let room = size(room.width, room.height - TOOLBAR_SPACE);
        let grid = match &self.arranged {
            Some(arranged) => arranged_size(arranged, &cells, room),
            None => grid_size(&cells, count, columns, room),
        };
        let Some(grid) = grid else {
            return;
        };
        // Showing video only, without the toolbar's height, to take back
        // after.
        let with_toolbar = (grid.height + TOOLBAR_SPACE).max(WINDOW_MIN_SIZE.height);
        let height = if self.video_only {
            grid.height.max(WINDOW_MIN_SIZE.height)
        } else {
            with_toolbar
        };
        self.toolbar_shed = with_toolbar - height;
        let content = size(grid.width.max(WINDOW_MIN_SIZE.width), height);
        log::debug!("sizing the window for its videos: {content:?}");
        screen::set_content_size(window, content, cx);
    }
}

/// How big a block's video shows, turned and adjusted, at a point a pixel;
/// an audio file's block takes the size its own window would have.
pub(in crate::player_window) fn shown_size(view: &Block) -> Option<Size<Pixels>> {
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

/// Blocks `arranged` so, each in a cell that fits the biggest of `cells`
/// (the sizes known), scaled down evenly to fit `room`. `None` if no size
/// is known.
fn arranged_size(
    arranged: &Node,
    cells: &[Size<Pixels>],
    room: Size<Pixels>,
) -> Option<Size<Pixels>> {
    let cell = cells.iter().copied().reduce(|a, b| a.max(&b))?;
    let full = needs(arranged, cell);
    let scale = (room.width / full.width)
        .min(room.height / full.height)
        .clamp(0., 1.);
    Some(size(
        (full.width * scale).round(),
        (full.height * scale).round(),
    ))
}

/// How big `node` is for each of its blocks' cells to be `cell` big, at
/// least, with the gaps between them.
fn needs(node: &Node, cell: Size<Pixels>) -> Size<Pixels> {
    let Node::Split(axis, parts) = node else {
        return match node {
            Node::Block(_) => cell,
            _ => Size::default(),
        };
    };
    let total: f32 = parts.iter().map(|part| part.share).sum();
    let gaps = BLOCK_GAP * parts.len().saturating_sub(1) as f32;
    let (mut along, mut across) = (Pixels::ZERO, Pixels::ZERO);
    for part in parts {
        let need = needs(&part.node, cell);
        let (length, breadth) = match axis {
            Axis::Row => (need.width, need.height),
            Axis::Column => (need.height, need.width),
        };
        // Its share of the length is as long as it needs.
        if part.share > 0. && total > 0. {
            along = along.max(length * (total / part.share));
        }
        across = across.max(breadth);
    }
    match axis {
        Axis::Row => size(along + gaps, across),
        Axis::Column => size(across, along + gaps),
    }
}

/// The screen the window is on, and putting the window on it.
pub(in crate::player_window) mod screen {
    use gpui::{App, Pixels, Size, Window, size};

    use super::SCREEN_MARGIN;
    use ui::frame;

    /// Returns the largest size of the content of `window` on its screen.
    pub fn room(window: &Window, cx: &App) -> Size<Pixels> {
        if let Some(room) = super::os::room(window) {
            return room;
        }
        let screen = window
            .display(cx)
            .map_or_else(|| window.bounds().size, |screen| screen.bounds().size);
        // Room for the panels and docks a desktop has.
        size(
            screen.width - SCREEN_MARGIN.width,
            screen.height - SCREEN_MARGIN.height,
        )
    }

    /// Resizes the content of `window` after the current update, and keeps its
    /// position as far as the screen allows.
    ///
    /// If the app draws the frame of the window, the margins of the frame are
    /// added.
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
