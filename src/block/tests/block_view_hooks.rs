//! A test's hooks into a block view: how many times it moved its window
//! and was rendered, what drawing it panics with, and what a test reads
//! and sets of it.

use media::spectrum::BANDS;

use super::*;

/// A test's hooks.
#[derive(Default)]
pub(crate) struct Hooked {
    /// How many times the picture or the header has moved the window.
    pub window_moves: usize,
    /// What drawing it next panics with.
    pub panic_while_drawing: Option<&'static str>,
    /// How many times it's been rendered.
    pub renders: usize,
}

impl Hooks for Hooked {
    fn moved_window(&mut self) {
        self.window_moves += 1;
    }

    fn rendering(&mut self) {
        self.renders += 1;
    }

    fn drawing(&self) {
        if let Some(why) = self.panic_while_drawing {
            panic!("{why}");
        }
    }
}

impl BlockView {
    /// Where the block is in its window, as the window last said.
    pub fn layout(&self) -> BlockLayout {
        self.layout
    }

    /// The sound's level, from 0 to 1, as its speaker shows it.
    pub fn level(&self) -> f32 {
        self.level
    }

    /// Its speaker shows `level`, falling from there, as if it had just
    /// played that loud: tests have no speaker to measure it at.
    pub fn set_level(&mut self, level: f32) {
        self.level = level;
    }

    /// Its wave moves toward `bands` for `frames`, as if they had just
    /// played.
    pub fn set_wave(&mut self, bands: [f32; BANDS], frames: usize) {
        for _ in 0..frames {
            self.wave.move_to(&bands);
        }
    }

    /// How far up the block its subtitles keep clear of, for the controls
    /// while they show: none while it has them hidden.
    pub fn subtitle_clearance(&self, cx: &App) -> Pixels {
        self.clearance(self.block.read(cx), cx)
    }

    /// Whether the pointer hides over the block now.
    pub fn pointer_hidden(&self, cx: &App) -> bool {
        self.hides_pointer(self.pinned(self.block.read(cx), cx))
    }
}
