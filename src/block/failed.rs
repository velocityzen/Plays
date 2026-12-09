//! A block that fails to draw, or to play on while its window doesn't
//! draw, says why in place of what it plays, as one whose file fails to
//! decode does, rather than closing Plays: a panic while drawing would
//! unwind into the system's drawing callback, and one while ticking out of
//! the window's timer, either of which ends the app.

use std::any::Any;
use std::panic::{self, AssertUnwindSafe};

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Window, div};

use super::Block;
use crate::block::block_view::BlockView;
use crate::media::decoder::panic_message;
use crate::ui::theme::Theme;

impl BlockView {
    /// The block as it's drawn, unless drawing it panicked: then it stops
    /// and shows why, and only that, until another file opens in it.
    pub(in crate::block) fn render_unless_failing(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.failed(cx) {
            match panic::catch_unwind(AssertUnwindSafe(|| self.render_block(window, cx))) {
                Ok(block) => return block.into_any_element(),
                Err(panic) => self.fail(&*panic, cx),
            }
        }
        let theme = Theme::get(window, cx);
        div()
            .id("player")
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.block)
            .child(self.render_content(self.block.read(cx), &theme, None, false, cx))
            .into_any_element()
    }

    /// Keep its block playing while its window doesn't draw, unless that or
    /// drawing it panicked: then it stops and says why, as when drawing it
    /// does, and isn't ticked again until another file opens in it.
    pub(in crate::block) fn tick_unless_failing(&mut self, cx: &mut Context<Self>) {
        if self.failed(cx) {
            return;
        }
        let ticked = panic::catch_unwind(AssertUnwindSafe(|| {
            self.update_block(cx, |block, cx| block.background_tick(cx))
        }));
        match ticked {
            Ok(retired) => {
                if let Some(picture) = retired {
                    self.retire(picture);
                }
            }
            Err(panic) => self.fail(&*panic, cx),
        }
    }

    /// Update its block, as `Entity::update` does, but give the block back
    /// before a panic in `update` unwinds on: gpui drops an entity whose
    /// update a panic unwinds through, leaving the app mid-update, so the
    /// block would be gone when it's failed, and nothing done after would
    /// take effect.
    pub(in crate::block) fn update_block<R>(
        &self,
        cx: &mut Context<Self>,
        update: impl FnOnce(&mut Block, &mut Context<Block>) -> R,
    ) -> R {
        self.block
            .update(cx, |block, cx| {
                panic::catch_unwind(AssertUnwindSafe(|| update(block, cx)))
            })
            .unwrap_or_else(|panic| panic::resume_unwind(panic))
    }

    /// Whether drawing or ticking the file it plays panicked.
    fn failed(&self, cx: &App) -> bool {
        self.drawing_failed == Some(self.block.read(cx).playback.openings())
    }

    /// Stop the block and say why: drawing or ticking it panicked with
    /// `panic`.
    fn fail(&mut self, panic: &(dyn Any + Send), cx: &mut Context<Self>) {
        let why = format!("it couldn't be drawn: {}", panic_message(panic));
        self.drawing_failed = Some(self.block.read(cx).playback.openings());
        self.block.update(cx, |block, _| {
            log::error!("{}: {why}", block.title);
            block.fail(why);
        });
    }
}

#[cfg(test)]
#[path = "tests/failed.rs"]
mod tests;
