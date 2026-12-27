//! Describes a window and its blocks as JSON for the API.
//!
//! The commands `window.ls`, `window.inspect`, `block.ls` and `block.inspect`
//! return these descriptions. This module also makes the snapshot of a window
//! from which the API finds its events.

use gpui::{App, Entity, Window};
use serde_json::{Map, Value, json};

use crate::api::events::{BlockSeen, WindowSeen};
use crate::block::Block;
use crate::player_window::PlayerWindow;
use crate::player_window::float::Frame;
use crate::screens;

impl PlayerWindow {
    /// Returns what the command `window.ls` says about the window.
    ///
    /// This is its id, its label, its title and the number of its blocks.
    /// `number` is the number of the window, which counts from 1 in the order
    /// of the shortcuts ⌥⌘1 to ⌥⌘9. `front` is `true` if the window is in
    /// front.
    pub fn summary(&self, number: usize, front: bool, cx: &App) -> Map<String, Value> {
        let mut summary = Map::new();
        summary.insert("id".into(), json!(self.id().to_string()));
        summary.insert("label".into(), json!(self.label));
        summary.insert("title".into(), json!(self.title(cx)));
        summary.insert("number".into(), json!(number));
        summary.insert("front".into(), json!(front));
        summary.insert("blocks".into(), json!(self.blocks.len()));
        summary
    }

    /// Returns what the command `window.inspect` says about the window.
    ///
    /// This adds the following to the [`summary`](Self::summary), with the
    /// same `number` and `front`:
    ///
    /// - Its bounds in points, and the id of its screen.
    /// - Whether it is in full screen, shows only its video, and stays above
    ///   other apps.
    /// - The panels that new blocks show over their videos.
    /// - Its blocks, as in [`blocks_listed`](Self::blocks_listed), instead of
    ///   their number.
    /// - The arrangement that the user made, or `null`, and the blocks that
    ///   float.
    pub fn inspect(
        &self,
        number: usize,
        front: bool,
        window: &Window,
        cx: &App,
    ) -> Map<String, Value> {
        let bounds = window.bounds();
        let mut inspected = self.summary(number, front, cx);
        inspected.extend([
            (
                "bounds".into(),
                json!({
                    "x": f32::from(bounds.origin.x),
                    "y": f32::from(bounds.origin.y),
                    "width": f32::from(bounds.size.width),
                    "height": f32::from(bounds.size.height),
                }),
            ),
            ("screen".into(), json!(screens::of(window, cx))),
            ("full_screen".into(), json!(window.is_fullscreen())),
            ("video_only".into(), json!(self.video_only)),
            ("on_top".into(), json!(self.on_top)),
            ("visible".into(), json!(self.over_video.visible())),
            ("blocks".into(), Value::from(self.blocks_listed(cx))),
            ("arranged".into(), json!(self.arranged_told(cx))),
            ("floating".into(), Value::from(self.floating_told(cx))),
        ]);
        inspected
    }

    /// Returns what the command `block.ls` says about each block.
    ///
    /// The blocks in the grid come first, in its order, and then those that
    /// float. Each entry is the summary of the block with these fields:
    ///
    /// - `number`: its place in this order, from 1.
    /// - `read`: its place in reading order, from 1.
    /// - `front`: whether the block gets the keys.
    /// - `floating`: its position and size if it floats, or else `null`.
    pub fn blocks_listed(&self, cx: &App) -> Vec<Value> {
        self.blocks
            .iter()
            .map(|block| {
                let about = block.read(cx).summary();
                Value::Object(self.placed(about, block, cx))
            })
            .collect()
    }

    /// Returns a snapshot of the window and its blocks. The API compares
    /// snapshots to find the events that it sends.
    pub fn seen(&self, window: &Window, cx: &App) -> WindowSeen {
        let id = |view: Entity<Block>| view.read(cx).id();
        let maximized = self
            .maximized
            .and_then(|maximized| {
                self.blocks
                    .iter()
                    .find(|block| block.entity_id() == maximized)
            })
            .map(|block| id(block.clone()));
        WindowSeen {
            id: self.id(),
            label: self.label.clone(),
            title: self.title(cx).to_string(),
            full_screen: window.is_fullscreen(),
            video_only: self.video_only,
            over_video: self.over_video,
            blocks: self
                .blocks
                .iter()
                .map(|block| BlockSeen {
                    floats: self.floats(block.entity_id()),
                    ..block.read(cx).seen()
                })
                .collect(),
            arranged: self.arranged_told(cx),
            floating: self.floating_told(cx),
            maximized,
            active: self.active_block().map(id),
        }
    }

    /// Returns what the command `block.inspect` says about `block`.
    ///
    /// This has the fields of [`blocks_listed`](Self::blocks_listed) and more,
    /// and also the id and the title of the window. Returns `None` if the
    /// block is not in this window.
    pub fn inspect_block(&self, block: &Entity<Block>, cx: &App) -> Option<Value> {
        self.place_of(block.entity_id())?;
        let mut inspected = self.placed(block.read(cx).inspect(cx), block, cx);
        inspected.insert("window".into(), json!(self.id().to_string()));
        inspected.insert("window_title".into(), json!(self.title(cx)));
        Some(Value::Object(inspected))
    }

    /// `about` its `block`, with its number in the grid and as the blocks
    /// are read (each from 1, null if it isn't here), whether keys go to
    /// it, and where it floats, or null.
    fn placed(
        &self,
        mut about: Map<String, Value>,
        block: &Entity<Block>,
        cx: &App,
    ) -> Map<String, Value> {
        let id = block.entity_id();
        let number = |at: Option<usize>| json!(at.map(|at| at + 1));
        let read = self.reading_order(cx).iter().position(|&other| other == id);
        let front = self.active_block().map(|front| front.entity_id()) == Some(id);
        about.insert("number".into(), number(self.place_of(id)));
        about.insert("read".into(), number(read));
        about.insert("front".into(), json!(front));
        let floating = self.float_frame(id).map(Frame::to_json);
        about.insert("floating".into(), json!(floating));
        about
    }
}
