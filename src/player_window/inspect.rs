//! What `window.ls`, `window.inspect`, `block.ls` and `block.inspect` say
//! of a window and its blocks, as JSON; and what events see of them.

use gpui::{App, Entity, Window};
use serde_json::{Map, Value, json};

use crate::api::events::{BlockSeen, WindowSeen};
use crate::block::Block;
use crate::player_window::PlayerWindow;
use crate::player_window::float::Frame;
use crate::screens;

impl PlayerWindow {
    /// What `window.ls` says of it: its id, label and title, its `number`
    /// (from 1, as ⌥⌘1 to ⌥⌘9 go to it), whether it's in `front`, and how
    /// many blocks it has.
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

    /// All `window.inspect` says of it: its summary; where it is, in
    /// points, and on which screen; whether it's full screen and floats
    /// on top; the panels over the video it shows in blocks opened in it;
    /// its blocks, as `block.ls` says; how they were arranged by hand; and
    /// those that float.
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

    /// What `block.ls` says of each block, in the grid's order, then those
    /// that float: its summary, its number there and as the blocks are read
    /// (each from 1), whether keys go to it, and where it floats.
    pub fn blocks_listed(&self, cx: &App) -> Vec<Value> {
        self.blocks
            .iter()
            .map(|block| {
                let about = block.read(cx).summary();
                Value::Object(self.placed(about, block, cx))
            })
            .collect()
    }

    /// What events see of it: its label, full screen, its blocks, how
    /// they were arranged by hand, those that float, the one filling it and
    /// the one keys go to.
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

    /// All `block.inspect` says of `block`, as `block.ls` does and more, with
    /// its window's id and title; none if it isn't here.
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
        let floating = self.float_frame(id).map(Frame::told);
        about.insert("floating".into(), json!(floating));
        about
    }
}
