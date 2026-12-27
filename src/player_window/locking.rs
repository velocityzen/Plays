//! Locks the shape of a window to its media, if this is on in Settings →
//! Windows.
//!
//! Each cell of the grid then has the shape of its picture. The window keeps
//! the shape of such a grid while the user resizes it. If the media changes,
//! the window gets the new shape and covers about the same area as before. A
//! window without video can have any size.

use std::collections::HashMap;

use gpui::{App, Context, EntityId, Pixels, Size, Window, size};

use crate::block::Block;
use crate::player_window::arrangement::Node;
use crate::player_window::fit::{screen, shown_size};
use crate::player_window::floating;
use crate::player_window::lock::{self, Shape};
use crate::player_window::over_video::free;
use crate::player_window::{PlayerWindow, TOOLBAR_SPACE};
use crate::settings::Settings;
use ui::frame;
use ui::theme::layout::WINDOW_MIN_SIZE;

/// What a window locked to its media keeps.
#[derive(Default)]
pub(in crate::player_window) struct Lock {
    /// How wide to its height each block's picture is: till a file it goes
    /// on to is known, the last one's. None for sound.
    pictures: HashMap<EntityId, f32>,
    /// The shape its window took last.
    taken: Option<Taken>,
}

/// The shape a window took.
#[derive(Clone, Copy)]
struct Taken {
    shape: Shape,
    /// How much its grid takes up, as the user has it: more than it does
    /// where the screen has less room for this shape.
    area: f32,
    /// How big its grid was made.
    size: Size<Pixels>,
}

impl Taken {
    /// How much a grid `now` big is to take up: what it does, resized by the
    /// user since, in the shape. Of any other size it's still on its way, or
    /// it's where the system put it.
    fn area(self, now: Size<Pixels>) -> f32 {
        if self.shape.has(now) && !same(self.size, now) {
            area(now)
        } else {
            self.area
        }
    }
}

fn area(size: Size<Pixels>) -> f32 {
    f32::from(size.width) * f32::from(size.height)
}

/// Whether `a` and `b` are the same size, to the pixel.
fn same(a: Size<Pixels>, b: Size<Pixels>) -> bool {
    let apart = |a: Pixels, b: Pixels| (f32::from(a) - f32::from(b)).abs() > 1.;
    !apart(a.width, b.width) && !apart(a.height, b.height)
}

/// How wide `block`'s picture is to its height, once that's known.
fn picture(block: &Block) -> Option<f32> {
    let (width, height) = block.framing()?.size;
    let ratio = width / height;
    (ratio.is_finite() && ratio > 0.).then_some(ratio)
}

impl PlayerWindow {
    /// How its blocks show: the one maximized alone, or as they're
    /// arranged, their cells as their pictures are where it's locked to
    /// them.
    pub(in crate::player_window) fn layout(&self, cx: &App) -> Option<Node> {
        Some(self.fitted(self.shown(cx)?, cx))
    }

    /// `node`, its blocks' cells as their pictures are, if it's locked to
    /// them.
    pub(in crate::player_window) fn fitted(&self, node: Node, cx: &App) -> Node {
        if self.shape_of(&node, cx).is_none() {
            return node;
        }
        lock::fitted(node, &|id| self.ratio(id, cx), self.room())
    }

    fn shown(&self, cx: &App) -> Option<Node> {
        match self.maximized.filter(|&id| self.block(id).is_some()) {
            Some(id) => Some(Node::Block(id)),
            None => self.arrangement(cx),
        }
    }

    /// The shape of `node`, if it's locked to its media and a block of it
    /// shows video.
    fn shape_of(&self, node: &Node, cx: &App) -> Option<Shape> {
        let video = |id: &EntityId| self.lock.pictures.contains_key(id);
        if !cx.global::<Settings>().lock_to_media || !node.blocks().iter().any(video) {
            return None;
        }
        Shape::of(node, &|id| self.ratio(id, cx))
    }

    /// How wide the block `id`'s cell is to its height, locked: as its
    /// picture is; else as it floats.
    fn ratio(&self, id: EntityId, cx: &App) -> f32 {
        let floats = || self.block(id).map(|block| floating::shape(block.read(cx)));
        (self.lock.pictures.get(&id).copied())
            .or_else(floats)
            .unwrap_or(1.)
    }

    /// A block's picture may be another shape: have the window take it.
    pub(in crate::player_window) fn picture_changed(&mut self, cx: &mut Context<Self>) {
        if self.note_pictures(cx) {
            cx.notify();
        }
    }

    /// Take note of how its blocks' pictures are now; whether any is
    /// another shape than it was.
    fn note_pictures(&mut self, cx: &App) -> bool {
        let mut pictures = HashMap::new();
        if cx.global::<Settings>().lock_to_media {
            for block in &self.blocks {
                let (id, block) = (block.entity_id(), block.read(cx));
                let sound = || block.player().info().is_some_and(|info| !info.has_video);
                let last = || self.lock.pictures.get(&id).copied().filter(|_| !sound());
                if let Some(picture) = picture(block).or_else(last) {
                    pictures.insert(id, picture);
                }
            }
        }
        let changed = pictures != self.lock.pictures;
        self.lock.pictures = pictures;
        changed
    }

    /// Keep the window in its media's shape, if it's locked to it: as it's
    /// drawn, sized anew if that changed since, where its size is its own to
    /// change; and held in it as the user resizes it.
    pub(in crate::player_window) fn follow_lock(&mut self, window: &mut Window, cx: &App) {
        self.note_pictures(cx);
        let shape = (self.shown(cx)).and_then(|node| self.shape_of(&node, cx));
        let Some(shape) = shape else {
            self.lock.taken = None;
            window.hold_shape(None);
            return;
        };
        // It's sized for the files opening into it once they're known.
        if self.fitting.is_some() {
            return;
        }
        let taken = self.lock.taken.filter(|taken| taken.shape == shape);
        if taken.is_none() && free(window) {
            self.take_shape(shape, self.grid_size(window), window, cx);
        }
        let (least, most) = self.limits(window, cx);
        let fits = shape.covering(0., least, most).is_some();
        let held = fits.then(|| shape.held(self.toolbar(), WINDOW_MIN_SIZE));
        window.hold_shape(held);
    }

    /// Size its grid, `now` big, for `shape`, taking up what it did, as far
    /// as the screen allows. One no size of which goes on the screen leaves
    /// it as it is.
    fn take_shape(&mut self, shape: Shape, now: Size<Pixels>, window: &mut Window, cx: &App) {
        let last = self.lock.taken;
        let area = last.map_or_else(|| area(now), |last| last.area(now));
        let (least, most) = self.limits(window, cx);
        let size = shape.covering(area, least, most);
        self.lock.taken = Some(Taken {
            shape,
            area,
            size: size.unwrap_or(now),
        });
        // Also where it's that size now: it may be on its way elsewhere.
        if let Some(size) = size {
            self.set_grid_size(size, window, cx);
        }
    }

    /// Size the window, locked to its media, for each of its videos to show
    /// at its own size or bigger, as far as the screen allows; whether it
    /// could.
    pub(in crate::player_window) fn fit_locked(&mut self, window: &mut Window, cx: &App) -> bool {
        self.note_pictures(cx);
        let Some(node) = self.shown(cx) else {
            return false;
        };
        let Some(shape) = self.shape_of(&node, cx) else {
            return false;
        };
        let own = |id| self.block(id).and_then(|block| shown_size(block.read(cx)));
        let (least, most) = self.limits(window, cx);
        let Some(size) = shape.at_own_size(&node, &|id| self.ratio(id, cx), &own, least, most)
        else {
            return false;
        };
        self.lock.taken = Some(Taken {
            shape,
            area: area(size),
            size,
        });
        self.toolbar_shed = TOOLBAR_SPACE - self.toolbar();
        self.set_grid_size(size, window, cx);
        true
    }

    /// Show the toolbar over its grid or not (`change`), the grid staying as
    /// big, if it's locked to its media and free to; whether it is.
    pub(in crate::player_window) fn keep_grid(
        &mut self,
        change: impl FnOnce(&mut Self),
        window: &mut Window,
        cx: &App,
    ) -> bool {
        let Some(taken) = self.lock.taken.filter(|_| free(window)) else {
            return false;
        };
        let now = self.grid_size(window);
        let area = taken.area(now);
        change(self);
        let (least, most) = self.limits(window, cx);
        let Some(size) = taken.shape.covering(area, least, most) else {
            return false;
        };
        self.lock.taken = Some(Taken {
            area,
            size,
            ..taken
        });
        self.toolbar_shed = TOOLBAR_SPACE - self.toolbar();
        self.set_grid_size(size, window, cx);
        true
    }

    /// How tall its toolbar is, out of full screen: none showing its video
    /// only.
    fn toolbar(&self) -> Pixels {
        if self.video_only {
            Pixels::ZERO
        } else {
            TOOLBAR_SPACE
        }
    }

    /// The least and the most its grid can be.
    fn limits(&self, window: &Window, cx: &App) -> (Size<Pixels>, Size<Pixels>) {
        let under = |all: Size<Pixels>| size(all.width, all.height - self.toolbar());
        (under(WINDOW_MIN_SIZE), under(screen::room(window, cx)))
    }

    /// How big its grid is: the window, less its frame's margins and its
    /// toolbar.
    fn grid_size(&self, window: &Window) -> Size<Pixels> {
        let inside = frame::inside(window.bounds().size, window.window_decorations());
        size(inside.width, inside.height - self.toolbar())
    }

    fn set_grid_size(&self, grid: Size<Pixels>, window: &mut Window, cx: &App) {
        log::debug!("sizing the window for the shape of its media: {grid:?}");
        let content = size(grid.width, grid.height + self.toolbar());
        screen::set_content_size(window, content, cx);
    }
}

#[cfg(test)]
#[path = "tests/locking.rs"]
mod tests;
