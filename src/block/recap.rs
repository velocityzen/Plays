//! Subtitles for a viewer who goes back to hear a line again.
//!
//! If the subtitles are off, they show for the part that plays again and for
//! the same time after it. Then the block shows what it showed before. A viewer
//! who goes back more than twice in a row looks for another part, and gets no
//! subtitles.

use std::time::{Duration, Instant};

use gpui::Context;

use super::Block;
use crate::settings::Settings;
use crate::time::Seconds;
use media::picking::{self, Showing};
use media::tracks::TrackKind;

/// The most steps back in a row of a viewer who missed a line.
const MAX_STEPS: u32 = 2;

/// The longest time from one step back to the next one in a row.
const IN_A_ROW: Duration = Duration::from_millis(1500);

/// How far playback can go back without a seek, in seconds. A device says
/// about where it is.
const UNSTEADY: f64 = 1.0;

/// What the last steps back do.
#[derive(Default)]
pub(super) enum Recap {
    /// Nothing, or no more.
    #[default]
    Off,
    /// They show subtitles.
    Showing(Lines),
    /// The viewer looks for another part.
    Searching { stepped: Instant },
}

impl Recap {
    /// Whether subtitles show only for a while.
    pub(super) fn is_showing(&self) -> bool {
        matches!(self, Self::Showing(_))
    }
}

/// The subtitles that show for a while.
pub(super) struct Lines {
    /// What showed before them.
    before: Option<Showing>,
    /// The steps back in a row, and when the last one was.
    steps: u32,
    stepped: Instant,
    /// Where the viewer went back from, and up to where they show.
    from: f64,
    until: f64,
    /// The seeks so far (`Playback::seeks`): a new one goes elsewhere.
    seeks: u64,
    /// Where the step back landed, and the jumps so far
    /// (`Playback::jumps`). None while it is on its way.
    landed: Option<(f64, u64)>,
}

impl Block {
    /// Moves playback `by` a time back, and shows subtitles for a while if the
    /// viewer seems to have missed a line.
    pub(super) fn go_back(&mut self, by: Seconds, cx: &mut Context<Self>) {
        // They can be over since the last tick.
        self.follow_recap(cx);
        let from = self.playback.heading_to();
        self.playback.seek_by(by);
        let (seeks, to) = self.playback.seeks();
        if to >= from {
            // At the start already.
            return;
        }
        let now = cx.background_executor().now();
        let in_a_row = |stepped: Instant| now.duration_since(stepped) <= IN_A_ROW;
        let (steps, from, before) = match std::mem::take(&mut self.recap) {
            Recap::Showing(lines) if !in_a_row(lines.stepped) => {
                (1, from.max(lines.from), lines.before)
            }
            Recap::Showing(lines) if lines.steps < MAX_STEPS => {
                (lines.steps + 1, from.max(lines.from), lines.before)
            }
            Recap::Showing(lines) => {
                self.show_again(lines.before, cx);
                self.recap = Recap::Searching { stepped: now };
                return;
            }
            Recap::Searching { stepped } if in_a_row(stepped) => {
                self.recap = Recap::Searching { stepped: now };
                return;
            }
            Recap::Searching { .. } | Recap::Off => {
                let Some((before, whole)) = self.missed_lines(cx) else {
                    return;
                };
                self.playback
                    .select_track(TrackKind::Subtitle, Some(whole), cx);
                self.playback.show_forced(false, cx);
                (1, from, before)
            }
        };
        self.recap = Recap::Showing(Lines {
            before,
            steps,
            stepped: now,
            from,
            until: from + (from - to),
            seeks,
            landed: None,
        });
    }

    /// What shows now, and the subtitle track with every line. None if one
    /// shows already, or can't for a while.
    fn missed_lines(&self, cx: &Context<Self>) -> Option<(Option<Showing>, usize)> {
        let settings = cx.global::<Settings>();
        if !settings.recap_subtitles || !self.playback.changes_subtitles_at_once() {
            return None;
        }
        let info = self.playback.local().info()?;
        let track = |index| {
            info.tracks(TrackKind::Subtitle)
                .find(|track| track.index == index)
        };
        let has_every_line = |index| track(index).is_some_and(|track| !track.forced);
        let shown = info.subtitle_track;
        if !info.has_video
            || shown.is_some_and(|index| has_every_line(index) && !info.forced_subtitles)
        {
            return None;
        }
        let picked = self.picked.subtitles.map(|picked| picked.track);
        let whole = picked
            .filter(|&picked| has_every_line(picked))
            .or_else(|| {
                let preferred = &settings.languages.subtitles;
                let languages = self.carried.subtitle_languages(preferred);
                picking::whole_subtitles(&languages, &info.tracks, info.audio_track)
            })?;
        let before = shown.map(|index| Showing {
            index,
            forced: info.forced_subtitles,
        });
        Some((before, whole))
    }

    /// Show what showed `before` the subtitles that showed for a while. What
    /// the user picked stays as it was.
    fn show_again(&mut self, before: Option<Showing>, cx: &mut Context<Self>) {
        let index = before.map(|before| before.index);
        self.playback.select_track(TrackKind::Subtitle, index, cx);
        if before.is_some_and(|before| before.forced) {
            self.playback.show_forced(true, cx);
        }
        cx.notify();
    }

    /// Take away the subtitles that show for a while, if any do.
    pub(super) fn end_recap(&mut self, cx: &mut Context<Self>) {
        if let Recap::Showing(lines) = std::mem::take(&mut self.recap) {
            self.show_again(lines.before, cx);
        }
    }

    /// Take away the subtitles that show for a while once it is over: played
    /// to its end, or gone elsewhere with a seek, a step or a loop.
    pub(super) fn follow_recap(&mut self, cx: &mut Context<Self>) {
        let position = self.position();
        let jumps = self.playback.jumps();
        let (seeks, _) = self.playback.seeks();
        let moving = self.playback.local().seeking_to().is_some();
        let Recap::Showing(lines) = &mut self.recap else {
            return;
        };
        let over = match lines.landed {
            _ if seeks != lines.seeks => true,
            None if moving => false,
            None => {
                lines.landed = Some((position, jumps));
                position >= lines.until
            }
            Some((at, then)) => {
                jumps != then || position >= lines.until || position < at - UNSTEADY
            }
        };
        if over {
            self.end_recap(cx);
        }
    }
}

#[cfg(test)]
#[path = "tests/recap.rs"]
mod tests;
