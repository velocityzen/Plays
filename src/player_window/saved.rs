//! What is saved of a window, so that it comes back when Plays starts again
//! (`crate::app::session`).
//!
//! This is its place, whether it is in full screen, its label, its blocks and
//! their arrangement, and the block in front. Whether windows float on top,
//! and whether they are locked to the size of their media, are settings, which
//! apply to every window.
//!
//! Blocks are saved by their index in the window.

use anyhow::Result;
use futures::channel::oneshot;
use gpui::prelude::*;
use gpui::{App, Context, EntityId, Window};
use serde::{Deserialize, Serialize};

use crate::block::{Block, Folders, SavedBlock, Saving};
use crate::player_window::arrangement::Node;
use crate::player_window::float::{Float, Frame, Home};
use crate::player_window::saved_arrangement::{Step, arrangement, steps};
use crate::player_window::{Place, PlayerWindow, PlayerWindowHandle, parse_label};
use crate::screens;

/// A window as it is saved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedWindow {
    /// The place of the window while it is not in full screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<Place>,
    #[serde(default)]
    shown: Shown,
    /// The label from the user, if there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    blocks: Vec<SavedBlock>,
    /// The arrangement that the user made. `None` if the blocks are in rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    arranged: Option<Vec<Step>>,
    /// The blocks that float, with the lowest one first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    floating: Vec<SavedFloat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    maximized: Option<usize>,
    /// The block that shortcuts go to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    front: Option<usize>,
}

/// Whether a window is in full screen.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Shown {
    #[default]
    Windowed,
    /// On the screen of its place.
    FullScreen,
    /// On another screen, where Output Device put it.
    FullScreenOn {
        screen: u32,
        /// The name of the screen, which identifies it if its id has changed.
        #[serde(default)]
        name: Option<String>,
    },
}

/// A floating block as it is saved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct SavedFloat {
    block: usize,
    frame: Frame,
    /// Its index in the grid before it floated.
    place: usize,
    /// The arrangement that the user had made then, which includes the block.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    arranged: Option<Vec<Step>>,
}

impl SavedWindow {
    /// Returns the blocks, to change what is saved of them.
    pub fn blocks_mut(&mut self) -> &mut [SavedBlock] {
        &mut self.blocks
    }

    /// Returns `true` if the window was in full screen, on any screen.
    pub fn is_full_screen(&self) -> bool {
        self.shown != Shown::Windowed
    }
}

impl PlayerWindow {
    /// Returns what to save of the window.
    ///
    /// Returns `None` if there is nothing to bring back: the window is empty,
    /// or other copies of Plays cast to all its blocks.
    pub fn saved(&self, saving: Saving, window: &Window, cx: &App) -> Option<SavedWindow> {
        let mut ids = Vec::new();
        let mut blocks = Vec::new();
        for block in &self.blocks {
            if let Some(saved) = block.read(cx).saved(saving) {
                ids.push(block.entity_id());
                blocks.push(saved);
            }
        }
        if blocks.is_empty() {
            return None;
        }
        let index = |id: EntityId| ids.iter().position(|&saved| saved == id);
        // Without the blocks that aren't saved, or that closed since.
        let arranged = |node: &Option<Node>| {
            let node = node.clone()?.only(&|id| ids.contains(&id))?;
            steps(&node, &index)
        };
        let floating = self.floating.iter().filter_map(|float| {
            Some(SavedFloat {
                block: index(float.id)?,
                frame: float.frame,
                place: float.home.place,
                arranged: arranged(&float.home.arranged),
            })
        });
        Some(SavedWindow {
            // Not of the screen that Output Device put it on.
            place: self.place.clone().map(|place| place.named(cx)),
            shown: self.saved_shown(window, cx),
            label: self.label.clone(),
            arranged: arranged(&self.arranged),
            floating: floating.collect(),
            maximized: self.maximized.and_then(index),
            front: (self.active_block()).and_then(|block| index(block.entity_id())),
            blocks,
        })
    }

    /// Whether it's in full screen, and where, or on its way there.
    fn saved_shown(&self, window: &Window, cx: &App) -> Shown {
        let full_screen = window.is_fullscreen() || window.is_entering_fullscreen();
        let screen = match (self.moving_to, &self.home) {
            (Some(screen), _) => Some(screen),
            (None, Some(_)) if full_screen => screens::of(window, cx),
            _ => None,
        };
        match screen {
            Some(screen) => {
                let mut connected = screens::connected(cx).into_iter();
                let name = connected.find(|connected| connected.id == screen);
                Shown::FullScreenOn {
                    screen,
                    name: name.map(|screen| screen.name),
                }
            }
            None if full_screen => Shown::FullScreen,
            None => Shown::Windowed,
        }
    }

    /// Tells the blocks that they were saved. See [`Block::note_saved`].
    pub fn note_saved(&self, cx: &mut App) {
        for block in &self.blocks {
            block.update(cx, |block, _| block.note_saved());
        }
    }

    /// Opens the window that was saved as `saved`, with its blocks paused. It
    /// is not in full screen yet ([`go_full_screen_as`](Self::go_full_screen_as)).
    ///
    /// The window is on the same screen if that is connected, and otherwise on
    /// the current screen. The files open in the background, so the window does
    /// not wait for a slow disk. `folders` lists each folder only once for all
    /// windows that open together. Returns an error if no window can open.
    pub fn bring_back(
        saved: &SavedWindow,
        folders: &mut Folders,
        cx: &mut App,
    ) -> Result<PlayerWindowHandle> {
        let opened = Self::open_window_where(saved.place.clone(), cx)?;
        opened.update(cx, |this, _, cx| this.fill(saved, folders, cx))?;
        Ok(opened)
    }

    /// Shows the window in full screen if it was so when it was `saved`, on
    /// the same screen if that is connected.
    pub fn go_full_screen_as(
        &mut self,
        saved: &SavedWindow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match &saved.shown {
            Shown::Windowed => {}
            Shown::FullScreen => window.toggle_fullscreen(),
            Shown::FullScreenOn { screen, name } => {
                let connected = screens::list(cx);
                if let Some(id) = screens::known_again(*screen, name.as_deref(), &connected) {
                    self.show_on_screen(id, window, cx);
                }
            }
        }
    }

    /// Returns a receiver for the moment when the window, on its way to full
    /// screen, is there or cannot go there. The sender is dropped if the window
    /// closes.
    pub fn entered_full_screen(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> oneshot::Receiver<()> {
        let (there, entered) = oneshot::channel();
        let mut there = Some(there);
        cx.observe_window_bounds(window, move |_, window, _| {
            if !window.is_entering_fullscreen()
                && let Some(there) = there.take()
            {
                there.send(()).ok();
            }
        })
        .detach();
        entered
    }

    /// Fill it, empty, with what was `saved` of it. What isn't right in that,
    /// as somebody changed the file, is left out.
    fn fill(&mut self, saved: &SavedWindow, folders: &mut Folders, cx: &mut Context<Self>) {
        let free = |label: &&str| !Self::label_taken(label, cx);
        self.label = saved
            .label
            .as_deref()
            .and_then(valid)
            .filter(free)
            .map(Into::into);
        let mixer = self.mixer(cx);
        let mut ids = Vec::new();
        for saved in &saved.blocks {
            let block = cx.new(|cx| {
                let mut block = Block::bring_back(saved, mixer.clone(), cx);
                block.set_over_video(self.over_video, cx);
                block.resume(cx);
                block.find_neighbors(folders, cx);
                block
            });
            let id = block.entity_id();
            let label = saved.label().and_then(valid);
            if let Some(label) = label.filter(|label| !self.block_label_taken(label, id, cx)) {
                block.update(cx, |block, cx| block.set_label(Some(label.to_owned()), cx));
            }
            ids.push(id);
            self.add_block(block, cx);
        }
        let arranged = |saved: &Option<Vec<Step>>| arrangement(saved.as_deref()?, &ids);
        for float in &saved.floating {
            let id = ids.get(float.block).copied().filter(|&id| !self.floats(id));
            self.floating.extend(id.map(|id| Float {
                id,
                frame: float.frame.in_range(),
                home: Home {
                    place: float.place,
                    arranged: arranged(&float.arranged),
                },
            }));
        }
        let grid = self.grid_ids();
        self.arranged = arranged(&saved.arranged).filter(|arranged| {
            let arranged = arranged.blocks();
            arranged.len() == grid.len() && arranged.iter().all(|id| grid.contains(id))
        });
        let id = |index: Option<usize>| ids.get(index?).copied();
        self.maximized = id(saved.maximized);
        self.active = id(saved.front);
        // Closed one by one from the one in front, they come in front in order.
        for &id in ids.iter().rev() {
            self.note_added_block(id);
        }
        if let Some(front) = self.active {
            self.note_front_block(front);
        }
        self.blocks_changed(cx);
    }
}

/// `label`, if it can be one.
fn valid(label: &str) -> Option<&str> {
    parse_label(label).ok().filter(|label| !label.is_empty())
}

#[cfg(test)]
#[path = "tests/saved.rs"]
mod tests;
