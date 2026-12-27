//! The view of the notes over a block (`osd`).
//!
//! A note is a line of text, or a reel that rolls to the selected value. It
//! shows for a moment and then fades out. A reel shows longer than a text. If
//! the system reduces motion, reels do not roll, and notes disappear at once.
//!
//! The active block also shows the note that an update is ready. It stays
//! above the other notes until the user dismisses it, or until Plays restarts
//! for the update.

use std::time::Duration;

use gpui::prelude::*;
use gpui::{AnyElement, App, Div, Window, div};

use super::block::Block;
use super::block_view::BlockView;
use super::osd::{Osd, Reel, ReelRow, Roll};
use crate::app::updates::{self, Notice};
use ui::components::{Button, ComponentSize, MenuRow, Panel, Sizable};
use ui::fade::faded;
use ui::motion;
use ui::theme::player::REEL_FADED;
use ui::theme::{menu, panel};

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
        let (now, quick) = (ui::now(cx), motion::quick(cx));
        let osd = block.osd().and_then(|(osd, shown)| {
            let shown = now.saturating_duration_since(shown);
            let left = osd.lasts().checked_sub(shown)?;
            let fade = faded(0., true, left, quick);
            let note = match osd {
                Osd::Text(text) => Panel::note(text.clone()).into_any_element(),
                Osd::Reel(reel) => render_reel(reel, shown, quick),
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

/// Creates the note about updates that `notice` describes, with its two
/// buttons.
///
/// If an update is ready, the buttons are Dismiss and Restart Now. If Plays
/// runs from the folder where it was downloaded, they are Not Now and Move to
/// Applications. The note takes all mouse events, so a click on it does not
/// reach the block.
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

/// A button on a note, as round as the note is.
pub(super) fn note_button(button: Button) -> Button {
    button.small().rounded_full()
}

/// The reel `shown` after a track or tone mapping was picked: it rolls a
/// row over `quick`, up from the one before in the middle to the one picked (down from
/// the one after, going back), which then has the one before above it and
/// the next below, faded. It's as wide as its widest row, so none is cut
/// short, unless the block is narrower.
fn render_reel(reel: &Reel, shown: Duration, quick: Duration) -> AnyElement {
    let count = reel.rows.len();
    let row_height = ComponentSize::Medium.pick(menu::ROW_HEIGHT);
    let t = faded(0., true, shown, quick);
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
            .map(|(at, row)| reel_row(("reel-width", at), row, true)),
    );
    Panel::new()
        .id("reel")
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
