//! Notes over a block on what a shortcut did: a line of text, or a reel of
//! tracks or tone mappings rolling to the one picked. They show for a
//! moment, a reel longer, then fade out.
//! Over the block keys go to, the note that an update is ready stays above
//! them until it's dismissed, or Plays restarts to install it.

use std::time::Duration;

use gpui::prelude::*;
use gpui::{AnyElement, App, Div, Window, div};

use super::block::Block;
use super::block_view::BlockView;
use super::osd::{Osd, Reel, ReelRow, Roll};
use crate::app::updates::{self, Notice};
use crate::ui::components::{Button, ComponentSize, MenuRow, Panel, Sizable};
use crate::ui::theme::motion::{OSD_DURATION, QUICK, REEL_DURATION};
use crate::ui::theme::player::REEL_FADED;
use crate::ui::theme::{menu, panel};

impl BlockView {
    /// The note showing, below the header and fading as it ends; none once
    /// it is over, nor while its window shows video only, `overlays` as far
    /// in as all over the video is as it does.
    pub(super) fn render_osd(
        &self,
        block: &Block,
        overlays: f32,
        window: &Window,
        cx: &App,
    ) -> Option<Div> {
        if overlays == 0. {
            return None;
        }
        let update = if self.layout.active && block.over_video().notes {
            updates::notice(cx)
        } else {
            None
        };
        let osd = block.osd.as_ref().and_then(|(osd, shown)| {
            let shown = shown.elapsed();
            let lasts = match osd {
                Osd::Text(_) => OSD_DURATION,
                Osd::Reel(_) => REEL_DURATION,
            };
            let left = lasts.checked_sub(shown)?;
            let fade = (left.as_secs_f32() / QUICK.as_secs_f32()).min(1.0);
            let note = match osd {
                Osd::Text(text) => Panel::note(text.clone()).into_any_element(),
                Osd::Reel(reel) => render_reel(reel, shown),
            };
            Some((note, fade))
        });
        // Once it's over, it's let go of as the block is next drawn.
        if osd.is_some() {
            window.request_animation_frame();
        }
        if update.is_none() && osd.is_none() {
            return None;
        }
        Some(
            notes_column()
                .opacity(overlays)
                .children(update.map(|notice| update_note(&notice)))
                .children(osd.map(|(note, fade)| div().opacity(fade).max_w_full().child(note))),
        )
    }
}

/// Where notes go over a block: under its header, each as wide as it needs
/// and no wider than the block, centered.
fn notes_column() -> Div {
    div()
        .absolute()
        .top(panel::TOP)
        .left_0()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(panel::NOTES_GAP)
}

/// The note saying what `notice` says of updating, with its buttons: an
/// update ready's Dismiss and Restart Now, or, for Plays where it was
/// downloaded, Not Now and Move to Applications. Pills as round as it is,
/// it takes the mouse, for its buttons, so a click on it doesn't reach the
/// block.
pub fn update_note(notice: &Notice) -> Div {
    let (selector, said, buttons) = match notice {
        Notice::Ready(found) => (
            "update-ready",
            format!("Plays {} is ready to install", found.version),
            [
                note_button(Button::new("update-dismiss", "Dismiss").ghost())
                    .on_click(|_, _, cx| updates::dismiss(cx)),
                note_button(Button::new("update-restart", "Restart Now").primary()).on_click(
                    |_, _, cx| {
                        // About says why, if it can't.
                        if let Err(why) = updates::restart(cx) {
                            log::warn!("{why}");
                        }
                    },
                ),
            ],
        ),
        Notice::Downloaded => (
            "move-offer",
            "Plays can't update itself where it was downloaded".to_owned(),
            [
                note_button(Button::new("move-not-now", "Not Now").ghost())
                    .on_click(|_, _, cx| updates::dismiss(cx)),
                note_button(Button::new("move-to-applications", "Move to Applications").primary())
                    .on_click(|_, _, cx| updates::move_to_applications(cx)),
            ],
        ),
    };
    let buttons = div().flex().items_center().gap_1().children(buttons);
    div().debug_selector(move || selector.into()).child(
        Panel::note(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(said)
                .child(buttons),
        )
        .occlude()
        // Its buttons' ends as round as the pill's, and as far in.
        .pr(panel::NOTE_PADDING_Y),
    )
}

/// A button on a note over the picture, as round as the note is: frosted
/// where it's primary, else just its label until hovered.
pub(super) fn note_button(button: Button) -> Button {
    button.overlay().small().rounded_full()
}

/// The reel `shown` after a track or tone mapping was picked: it rolls a
/// row, up from the one before in the middle to the one picked (down from
/// the one after, going back), which then has the one before above it and
/// the next below, faded. It's as wide as its widest row, so none is cut
/// short, unless the block is narrower.
fn render_reel(reel: &Reel, shown: Duration) -> AnyElement {
    let count = reel.rows.len();
    let row_height = ComponentSize::Medium.pick(menu::ROW_HEIGHT);
    let t = (shown.as_secs_f32() / QUICK.as_secs_f32()).min(1.0);
    let rolled = 1.0 - (1.0 - t).powi(3);
    let (from, rows): (f32, &[isize]) = match reel.roll {
        _ if count < 2 => (0.0, &[0]),
        // The one two before is in view above until it rolls out.
        Roll::Forward => (1.0, &[-2, -1, 0, 1]),
        // The one two after is in view below until it rolls out.
        Roll::Back => (-1.0, &[-1, 0, 1, 2]),
        Roll::Still => (0.0, &[-1, 0, 1]),
    };
    let rows = rows.iter().filter_map(|&row| {
        let distance = row as f32 + from * (1.0 - rolled);
        let opacity = reel_opacity(distance, count, reel.ends);
        if opacity <= 0.0 {
            return None;
        }
        Some(
            reel_row(("reel", (row + 2) as usize), reel.row(row)?, row == 0)
                .overlay()
                .absolute()
                .left_0()
                .right_0()
                .top(row_height * (1.0 + distance))
                .opacity(opacity),
        )
    });
    // Every row, unseen and taking no height, sets how wide it is: the
    // rows rolling are placed over it, so they don't.
    let widest = div().invisible().h_0().overflow_hidden().children(
        reel.rows
            .iter()
            .enumerate()
            .map(|(at, row)| reel_row(("reel-width", at), row, true).overlay()),
    );
    Panel::new()
        .id("reel")
        .overlay()
        .max_w_full()
        .p(menu::PADDING)
        .child(
            div()
                .relative()
                .h(row_height * 3.)
                .overflow_hidden()
                .children(rows),
        )
        .child(widest)
        .into_any_element()
}

/// A row on the reel, checked if it's the one picked, as the tracks menu
/// draws its rows.
fn reel_row(id: impl Into<gpui::ElementId>, row: &ReelRow, checked: bool) -> MenuRow {
    MenuRow::new(id, row.label.clone())
        .checked(checked)
        .when_some(row.detail.clone(), |menu_row, detail| {
            menu_row.detail(div().text_xs().child(detail))
        })
}

/// How bright a row on the reel is `distance` rows from the middle (below
/// is positive): full there, faded a row away, gone half a row further.
/// Going round two, the one above is the one below, so only that shows;
/// a reel with `ends` shows what's either side.
fn reel_opacity(distance: f32, count: usize, ends: bool) -> f32 {
    let neighbor = match count {
        0 | 1 => 0.0,
        2 if !ends && distance < 0.0 => 0.0,
        _ => REEL_FADED,
    };
    let away = distance.abs();
    if away <= 1.0 {
        1.0 + (neighbor - 1.0) * away
    } else {
        neighbor * (1.0 - (away - 1.0) * 2.0).max(0.0)
    }
}

#[cfg(test)]
#[path = "tests/osd_view.rs"]
mod tests;
