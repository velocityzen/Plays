//! The console over a block: what plays in it, stream by stream as the
//! file has them, and how playback is going (`console`), in a panel that
//! scrolls where the block is too short for it.

use gpui::prelude::*;
use gpui::{App, Div, Hsla, div};

use super::block::Block;
use super::block_view::BlockView;
use super::console::Row;
use crate::ui::components::Panel;
use crate::ui::theme::console::{FONT, LABEL_WIDTH, MAX_WIDTH};
use crate::ui::theme::overlay;
use crate::ui::theme::panel;

impl BlockView {
    pub(super) fn render_console(&self, block: &Block, cx: &App) -> Option<Div> {
        if !block.shows_console() {
            return None;
        }
        // Apart by margins, not a flex gap: the panel is a block, which
        // taffy sizes at the width its lines wrap to (a flex column in
        // the row it's in is as tall as they'd be unwrapped).
        let sections = (block.console_sections().into_iter().enumerate()).map(|(at, (_, rows))| {
            lines(rows, overlay::text_muted()).when(at > 0, |this| this.mt_2())
        });
        // Within the block, above its controls: its lines wrap where it's
        // narrow, and it scrolls where it's short.
        Some(
            div()
                .debug_selector(|| "console-room".into())
                .absolute()
                .top(panel::TOP)
                .left(panel::INSET)
                .right(panel::INSET)
                .bottom(self.clearance(block, cx) + panel::INSET)
                .flex()
                .items_start()
                .child(
                    Panel::new()
                        .overlay()
                        .id("console")
                        .scrollable()
                        .min_w_0()
                        .max_w(MAX_WIDTH)
                        .max_h_full()
                        .font_family(FONT)
                        .text_xs()
                        .text_color(overlay::text())
                        .children(sections),
                ),
        )
    }
}

/// Lines of the console, one under the other: what each is about, in
/// `muted`, in a column, and what is known beside it.
pub(super) fn lines(rows: Vec<Row>, muted: Hsla) -> Div {
    div()
        .flex()
        .flex_col()
        .children(rows.into_iter().map(|(label, value)| {
            div()
                .flex()
                .gap_3()
                .child(
                    div()
                        .flex_none()
                        .w(LABEL_WIDTH)
                        .text_color(muted)
                        .child(label),
                )
                .child(div().min_w_0().child(value))
        }))
}

#[cfg(test)]
#[path = "tests/console_view.rs"]
mod tests;
