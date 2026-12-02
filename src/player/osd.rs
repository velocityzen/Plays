//! Notes over a block on what a shortcut did: a line of text, or the reel of
//! tracks rolling to the one picked. They show for a moment, then fade out.
//! Over the block keys go to, the note that an update is ready stays above
//! them until it's dismissed, or Plays restarts to install it.

use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Div, SharedString, Window, div};

use super::PlayerView;
use super::tracks::{TrackChoice, track_row};
use crate::app::updates::{self, Notice};
use crate::ui::components::{Button, ComponentSize, Panel, Sizable};
use crate::ui::theme::motion::{OSD_DURATION, OSD_FADE, REEL_ROLL};
use crate::ui::theme::player::{NOTE_TOP, REEL_FADED, TRACK_MENU_WIDTH};
use crate::ui::theme::{menu, panel};

/// The note over a block on what a shortcut did.
pub(super) enum Osd {
    Text(SharedString),
    /// A track picked with a shortcut.
    Reel(TrackReel),
}

/// The tracks of a kind on a reel, like a slot machine's: the one picked
/// in the middle, the ones before and after it faded above and below.
pub(super) struct TrackReel {
    /// In the order shortcuts go through them.
    pub(super) choices: Vec<TrackChoice>,
    /// The one picked.
    pub(super) at: usize,
}

impl PlayerView {
    /// Show a note on what's wrong, or why a shortcut did nothing: these
    /// show with notes hidden too.
    pub fn note(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.osd = Some((Osd::Text(text.into()), Instant::now()));
        cx.notify();
    }

    /// Show a note on what a shortcut changed, like the volume, unless the
    /// block has notes hidden.
    pub fn note_change(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        if self.over_video().notes {
            self.note(text, cx);
        } else {
            cx.notify();
        }
    }

    /// Roll the reel to the track a shortcut picked, unless the block has
    /// the track switcher hidden.
    pub(super) fn roll_reel(&mut self, reel: TrackReel, cx: &mut Context<Self>) {
        if self.over_video().track_switcher {
            self.osd = Some((Osd::Reel(reel), Instant::now()));
        }
        cx.notify();
    }

    /// The note showing, if it's a line of text.
    #[cfg(test)]
    pub fn noted(&self) -> Option<String> {
        match &self.osd {
            Some((Osd::Text(text), _)) => Some(text.to_string()),
            _ => None,
        }
    }

    /// Whether the reel of tracks shows.
    #[cfg(test)]
    pub fn reels(&self) -> bool {
        matches!(self.osd, Some((Osd::Reel(_), _)))
    }

    /// The note showing, below the header and fading as it ends; none once
    /// it is over.
    pub(super) fn render_osd(&mut self, window: &mut Window, cx: &App) -> Option<Div> {
        let update = if self.layout.active && self.over_video().notes {
            updates::notice(cx)
        } else {
            None
        };
        let osd = self.osd.as_ref().and_then(|(osd, shown)| {
            let shown = shown.elapsed();
            let left = OSD_DURATION.checked_sub(shown)?;
            let fade = (left.as_secs_f32() / OSD_FADE.as_secs_f32()).min(1.0);
            let note = match osd {
                Osd::Text(text) => Panel::note(text.clone()).into_any_element(),
                Osd::Reel(reel) => render_reel(reel, shown),
            };
            Some((note, fade))
        });
        if osd.is_some() {
            window.request_animation_frame();
        } else {
            self.osd = None;
        }
        if update.is_none() && osd.is_none() {
            return None;
        }
        Some(
            div()
                .absolute()
                .top(NOTE_TOP)
                .left_0()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap(panel::NOTES_GAP)
                .children(update.map(|notice| update_note(&notice)))
                .children(osd.map(|(note, fade)| div().opacity(fade).child(note))),
        )
    }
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

/// The reel `shown` after a track was picked: it rolls up a row, from the
/// one before in the middle to the one picked, which then has the one
/// before above it and the next below, faded.
fn render_reel(reel: &TrackReel, shown: Duration) -> AnyElement {
    let count = reel.choices.len();
    let row_height = ComponentSize::Medium.pick(menu::ROW_HEIGHT);
    let t = (shown.as_secs_f32() / REEL_ROLL.as_secs_f32()).min(1.0);
    let rolled = 1.0 - (1.0 - t).powi(3);
    // Rows from the middle once rolled: the one two before is in view above
    // until it rolls out.
    let rows: &[isize] = if count > 1 { &[-2, -1, 0, 1] } else { &[0] };
    let rows = rows.iter().filter_map(|&row| {
        let distance = row as f32 + if count > 1 { 1.0 - rolled } else { 0.0 };
        let opacity = reel_opacity(distance, count);
        if opacity <= 0.0 {
            return None;
        }
        let at = (reel.at as isize + row).rem_euclid(count as isize) as usize;
        Some(
            track_row(("reel", (row + 2) as usize), &reel.choices[at], row == 0)
                .overlay()
                .absolute()
                .left_0()
                .right_0()
                .top(row_height * (1.0 + distance))
                .opacity(opacity),
        )
    });
    Panel::new()
        .overlay()
        .w(TRACK_MENU_WIDTH)
        .p(panel::REEL_PADDING)
        .child(
            div()
                .relative()
                .h(row_height * 3.)
                .overflow_hidden()
                .children(rows),
        )
        .into_any_element()
}

/// How bright a row on the reel is `distance` rows from the middle (below
/// is positive): full there, faded a row away, gone half a row further.
/// With two tracks the one above is the one below, so only that shows.
fn reel_opacity(distance: f32, count: usize) -> f32 {
    let neighbor = match count {
        0 | 1 => 0.0,
        2 if distance < 0.0 => 0.0,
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
#[path = "tests/osd.rs"]
mod tests;
