//! The blocks that float over the others: each out of the grid, where its
//! `Frame` says, over those that floated before it or were clicked before
//! it. One block at least stays in the grid: once the last there floats or
//! goes, the lowest floating one takes its place.

use gpui::{App, Context, EntityId};
use serde_json::{Value, json};

use crate::block::Block;
use crate::player_window::PlayerWindow;
use crate::player_window::float::{Float, Frame, Home};
use crate::player_window::focus::Toward;

impl PlayerWindow {
    /// The blocks floating, the lowest first.
    pub(in crate::player_window) fn floating(&self) -> &[Float] {
        &self.floating
    }

    /// Whether the block `id` floats.
    pub fn floats(&self, id: EntityId) -> bool {
        self.floating.iter().any(|float| float.id == id)
    }

    /// The blocks that don't float, in the grid's order.
    pub(in crate::player_window) fn grid_ids(&self) -> Vec<EntityId> {
        self.block_ids()
            .into_iter()
            .filter(|&id| !self.floats(id))
            .collect()
    }

    /// Where its block `id` floats, if it does.
    pub fn float_frame(&self, id: EntityId) -> Option<Frame> {
        (self.floating.iter())
            .find(|float| float.id == id)
            .map(|float| float.frame)
    }

    /// Float its block `id` over the others, where `set` puts it: from
    /// where it floats, or else from where one starts to. The others take
    /// its room. Shortcuts still go to the block they went to, and none
    /// fills the window. False for the window's only block, which has
    /// nothing to float over.
    pub fn float_block(
        &mut self,
        id: EntityId,
        set: impl FnOnce(&mut Frame),
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((place, block)) = self.place_of(id).zip(self.block(id)) else {
            return false;
        };
        if self.blocks.len() < 2 {
            return false;
        }
        let shape = shape(block.read(cx));
        // The first of them, with none in front yet, may be another after.
        self.active = self.active_block().map(|block| block.entity_id());
        if let Some(float) = self.floating.iter_mut().find(|float| float.id == id) {
            set(&mut float.frame);
        } else {
            let others: Vec<Frame> = self.floating.iter().map(|float| float.frame).collect();
            let mut frame = Frame::new(shape, self.room(), &others);
            set(&mut frame);
            let home = Home {
                place,
                arranged: self.arranged.clone(),
            };
            self.arrange_without(id);
            self.floating.push(Float { id, frame, home });
        }
        self.maximized = None;
        self.blocks_changed(cx);
        true
    }

    /// Put its floating block `id` where `frame` says, as the mouse left it.
    pub(in crate::player_window) fn put_float(
        &mut self,
        id: EntityId,
        frame: Frame,
        cx: &mut Context<Self>,
    ) {
        if let Some(float) = self.floating.iter_mut().find(|float| float.id == id) {
            float.frame = frame;
            self.blocks_changed(cx);
        }
    }

    /// Put its floating block `id` back in the grid: where it was, if the
    /// others are still as they were then, or else at its place in their
    /// order, or, arranged by hand since, beside the last of them. One that
    /// doesn't float stays.
    pub fn dock_block(&mut self, id: EntityId, cx: &mut Context<Self>) {
        let Some(home) = self.land(id) else {
            return;
        };
        self.active = self.active_block().map(|block| block.entity_id());
        let grid: Vec<EntityId> = (self.grid_ids().into_iter())
            .filter(|&other| other != id)
            .collect();
        let as_it_was = home
            .arranged
            .and_then(|was| was.only(&|other| other == id || grid.contains(&other)))
            .filter(|was| was.clone().without(id) == self.arrangement_of(&grid, cx));
        if as_it_was.is_some() {
            self.arranged = as_it_was;
        } else if self.arranged.is_some() {
            self.arrange_added(id);
        } else if let Some(from) = self.place_of(id) {
            let block = self.blocks.remove(from);
            self.blocks.insert(home.place.min(grid.len()), block);
        }
        self.blocks_changed(cx);
    }

    /// Have the block `id` float no longer, whatever the grid does with it;
    /// where it was before, if it did.
    pub(in crate::player_window) fn land(&mut self, id: EntityId) -> Option<Home> {
        let at = self.floating.iter().position(|float| float.id == id)?;
        Some(self.floating.remove(at).home)
    }

    /// The blocks `a` and `b` in each other's places: where one floats, the
    /// other does from now on.
    pub(in crate::player_window) fn swap_floating(&mut self, a: EntityId, b: EntityId) {
        for float in &mut self.floating {
            if float.id == a {
                float.id = b;
            } else if float.id == b {
                float.id = a;
            }
            let home = &mut float.home;
            home.arranged = home.arranged.take().map(|was| was.swapped(a, b));
        }
    }

    /// Put the block `id` over the others that float, if it does; whether
    /// it wasn't.
    pub(in crate::player_window) fn raise(&mut self, id: EntityId) -> bool {
        let Some(at) = self.floating.iter().position(|float| float.id == id) else {
            return false;
        };
        let over = self.floating.len() - at - 1;
        self.floating[at..].rotate_left(1);
        over > 0
    }

    /// The block `id` was clicked (`note_front_block`): floating, it goes
    /// over the others that do.
    pub(in crate::player_window) fn press_block(&mut self, id: EntityId, cx: &mut Context<Self>) {
        self.note_front_block(id);
        if self.raise(id) {
            self.blocks_changed(cx);
        }
    }

    /// With none left in the grid, have the lowest floating block fill it.
    pub(in crate::player_window) fn keep_one_in_grid(&mut self) {
        if !self.floating.is_empty() && self.floating.len() >= self.blocks.len() {
            self.floating.remove(0);
        }
    }

    /// Move the floating block `id` to the next place `toward` there: the
    /// left, the middle or the right, or the top, the middle or the bottom.
    pub(in crate::player_window) fn step_float(&mut self, id: EntityId, toward: Toward) {
        if let Some(float) = self.floating.iter_mut().find(|float| float.id == id)
            && let Some(frame) = float.frame.stepped(toward)
        {
            float.frame = frame;
        }
    }

    /// The block in the grid `toward` the floating block `id`: the one just
    /// past its edge there, level with its middle.
    pub(in crate::player_window) fn beside_float(
        &self,
        id: EntityId,
        toward: Toward,
        cx: &App,
    ) -> Option<EntityId> {
        let frame = self.float_frame(id)?;
        let room = self.room();
        let bounds = frame.bounds(shape(self.block(id)?.read(cx)), room);
        self.fitted(self.arrangement(cx)?, cx)
            .beyond(bounds, toward, room)
    }

    /// The blocks floating, the lowest first, as `window.inspect` and
    /// events tell them: each by its id, and where it is.
    pub(in crate::player_window) fn floating_told(&self, cx: &App) -> Vec<Value> {
        self.floating
            .iter()
            .filter_map(|float| {
                let mut told = float.frame.told();
                let block = self.block(float.id)?.read(cx).id().to_string();
                told.as_object_mut()?.insert("block".into(), json!(block));
                Some(told)
            })
            .collect()
    }
}

/// How wide `block` is to its height, floating: as its picture shows; a
/// square for sound; and 16:9 while its file is still opening.
pub(in crate::player_window) fn shape(block: &Block) -> f32 {
    match block.framing() {
        Some(framing) => {
            let (width, height) = framing.size;
            width / height
        }
        None if block.player().info().is_some_and(|info| !info.has_video) => 1.,
        None => 16. / 9.,
    }
}

#[cfg(test)]
#[path = "tests/floating.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/floating_properties.rs"]
mod properties;
