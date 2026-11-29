//! Skipping the intro or credits playing, as a file's chapters mark them:
//! a button over the picture while they play, and a command. Past credits
//! a file ends with, the next episode plays: the next file in its
//! playlist, or else the one in its folder numbered one more.

use std::path::Path;

use gpui::prelude::*;
use gpui::{App, Context, Div, MouseButton, div};

use super::PlayerView;
use super::osd::note_button;
use crate::media::chapters::{self, Part};
use crate::ui::components::{Button, Panel};
use crate::ui::theme::panel;
use crate::ui::theme::player::CONTROLS_INSET;

/// How near its end skipping goes for it to count as going to the end:
/// past credits that run to it, the next episode plays instead.
const AT_END: f64 = 0.5;

/// What skipping does now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Skip {
    /// Plays on from this time, past the intro or credits.
    Past(Part, f64),
    /// Plays the next episode, past the credits this one ends with
    /// (`PlayerView::open_next_episode`).
    NextEpisode,
}

impl Skip {
    /// What its button says.
    pub fn label(self) -> &'static str {
        match self {
            Skip::Past(Part::Intro, _) => "Skip Intro",
            Skip::Past(Part::Credits, _) => "Skip Credits",
            Skip::NextEpisode => "Next Episode",
        }
    }
}

impl PlayerView {
    /// What skipping does now, if anything: on to the next file over a
    /// video's last seconds, as its countdown to it, or the button left
    /// once that's called off, shows (`up_next_now`); else past the intro
    /// or credits playing or, past credits that run to its end, on to the
    /// next episode, where there's one (`has_next_episode`).
    pub fn skip_now(&self, cx: &App) -> Option<Skip> {
        if self.up_next_now(cx).is_some() {
            return Some(Skip::NextEpisode);
        }
        let (part, to) = chapters::skip(&self.chapters(), self.position())?;
        let ends = self
            .duration()
            .is_some_and(|duration| to > duration - AT_END);
        match (ends, part) {
            (false, _) => Some(Skip::Past(part, to)),
            (true, Part::Credits) if self.has_next_episode() => Some(Skip::NextEpisode),
            (true, _) => None,
        }
    }

    /// Skip as `skip_now` says, or say there's nothing to.
    pub fn skip(&mut self, cx: &mut Context<Self>) {
        match self.skip_now(cx) {
            Some(Skip::Past(_, to)) => {
                self.seek(to);
                cx.notify();
            }
            Some(Skip::NextEpisode) => self.open_next_episode(cx),
            None => self.note("Nothing to skip", cx),
        }
    }

    /// Whether there's a next episode: the next file in its playlist, if it
    /// has one, else the file in its folder numbered one more, not just the
    /// one after it by name, as one that plays to its end goes on to.
    fn has_next_episode(&self) -> bool {
        match self.playlist {
            Some(_) => self.has_beside(1),
            None => self.next_episode().is_some(),
        }
    }

    /// Play the next episode, as `has_next_episode` finds it.
    pub(super) fn open_next_episode(&mut self, cx: &mut Context<Self>) {
        if self.playlist.is_some() {
            self.open_neighbor(1, cx);
        } else if let Some(next) = self.next_episode().map(Path::to_owned) {
            self.play_instead(next, cx);
        }
    }

    /// The button that skips, low on the right above the controls, while
    /// there's something to skip: a note's, just its label until hovered,
    /// on a note of its own, as an update ready's Dismiss is. Presses on it
    /// don't reach the picture under it.
    pub(super) fn render_skip(&self, cx: &mut Context<Self>) -> Option<Div> {
        let skip = self.skip_now(cx)?;
        let button = note_button(Button::new("skip", skip.label()).ghost())
            .on_click(cx.listener(|this, _, _, cx| this.skip(cx)));
        Some(
            div()
                .absolute()
                .right(CONTROLS_INSET)
                .bottom(self.subtitle_clearance() + CONTROLS_INSET)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    Panel::note(button)
                        .id("skip-note")
                        // As far in on its ends as above and below.
                        .px(panel::NOTE_PADDING_Y),
                ),
        )
    }
}

#[cfg(test)]
#[path = "tests/skip.rs"]
mod tests;
