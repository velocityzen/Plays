//! The console over a block: what plays in it, stream by stream as the
//! file has them, and how playback is going (`console`), in a panel that
//! scrolls where the block is too short for it.

use gpui::prelude::*;
use gpui::{App, Div, div};

use super::block::Block;
use super::block_view::BlockView;
use super::console::{Facts, describe, sections};
use crate::ui::components::Panel;
use crate::ui::theme::console::{FONT, LABEL_WIDTH, MAX_WIDTH};
use crate::ui::theme::overlay;
use crate::ui::theme::panel;

impl BlockView {
    pub(super) fn render_console(&self, block: &Block, cx: &App) -> Option<Div> {
        if !block.shows_console() {
            return None;
        }
        let player = block.player();
        let info = player.info();
        let facts = Facts {
            source: player.source().to_string(),
            info: info.as_deref(),
            stats: player.stats(),
            position: player.position(),
            duration: player.duration().filter(|_| !player.is_live()),
            picture: player.frame().map(|frame| describe(&frame)),
            output_rate: player.mixer().map(|mixer| mixer.sample_rate()),
            audio_delay: player.audio_delay(),
            subtitle_delay: player.subtitle_delay(),
            buffering: player.is_buffering(),
            network: player.is_network(),
        };
        // Apart by margins, not a flex gap: the panel is a block, which
        // taffy sizes at the width its lines wrap to (a flex column in
        // the row it's in is as tall as they'd be unwrapped).
        let sections = sections(&facts).into_iter().enumerate().map(|(at, rows)| {
            div()
                .when(at > 0, |this| this.mt_2())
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
                                .text_color(overlay::text_muted())
                                .child(label),
                        )
                        .child(div().min_w_0().child(value))
                }))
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

#[cfg(test)]
#[path = "tests/console_view.rs"]
mod tests;
