//! What `window.ls`, `window.inspect`, `block.ls` and `block.inspect` say
//! of a window and its blocks, as JSON; and what events see of them.

use gpui::{App, Entity, Window};
use serde_json::{Map, Value, json};

use crate::api::events::WindowSeen;
use crate::block::Block;
use crate::player_window::PlayerWindow;
use crate::screens;

impl PlayerWindow {
    /// What `window.ls` says of it: its id, label and title, its `number`
    /// (from 1, as ⌘1 to ⌘9 go to it), whether it's in `front`, and how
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
    /// its blocks, as `block.ls` says; and how they were arranged by hand.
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
        ]);
        inspected
    }

    /// What `block.ls` says of each block, in the grid's order: its summary,
    /// its number there (from 1), and whether keys go to it.
    pub fn blocks_listed(&self, cx: &App) -> Vec<Value> {
        let front = self.active_block().map(|block| block.entity_id());
        self.blocks
            .iter()
            .enumerate()
            .map(|(at, block)| {
                let view = block.read(cx);
                let front = Some(block.entity_id()) == front;
                Value::Object(placed(view.summary(), at, front))
            })
            .collect()
    }

    /// What events see of it: its label, full screen, its blocks, how
    /// they were arranged by hand, the one filling it and the one keys go
    /// to.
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
                .map(|block| block.read(cx).seen())
                .collect(),
            arranged: self.arranged_told(cx),
            maximized,
            active: self.active_block().map(id),
        }
    }

    /// All `block.inspect` says of `block`, as `block.ls` does and more, with
    /// its window's id and title; none if it isn't here.
    pub fn inspect_block(&self, block: &Entity<Block>, cx: &App) -> Option<Value> {
        let at = self.blocks.iter().position(|other| other == block)?;
        let front = self.active_block().as_ref() == Some(block);
        let mut inspected = placed(block.read(cx).inspect(cx), at, front);
        inspected.insert("window".into(), json!(self.id().to_string()));
        inspected.insert("window_title".into(), json!(self.title(cx)));
        Some(Value::Object(inspected))
    }
}

/// `about` a block, with its number in the grid (it's at `at`, from 0) and
/// whether it's in `front`.
fn placed(mut about: Map<String, Value>, at: usize, front: bool) -> Map<String, Value> {
    about.insert("number".into(), json!(at + 1));
    about.insert("front".into(), json!(front));
    about
}
