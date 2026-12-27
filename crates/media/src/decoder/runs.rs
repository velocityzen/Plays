//! Divides the frames of a video between two decoders.
//!
//! The frames are split into runs, and the decoder of the player and the
//! second one (`twin`) take turns. The frames are then queued in their
//! original order, even if one decoder is far ahead.

use std::collections::VecDeque;

use ffmpeg::frame;
use ffmpeg_next as ffmpeg;

use super::twin::{Job, Out, PACKETS_AHEAD, Twin};

/// A run of frames given out, from a keyframe that closes off those
/// before it to the next (`twin`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Run {
    /// Whether the twin decodes it, not its own decoder.
    pub(super) twin: bool,
    /// Whether its packets are still coming: its end isn't given.
    pub(super) open: bool,
}

/// The runs given out, and the second decoder.
#[derive(Default)]
pub(super) struct Runs {
    /// Decodes every other run, started for the first; `Err` where none
    /// could be had, or once it's gone, after which its own decoder
    /// decodes them all.
    pub(super) twin: Option<Result<Twin, ()>>,
    /// The runs given out since its own last decoded alone, the last still
    /// taking packets, oldest first: their frames are queued in turn.
    /// None while it decodes alone, its frames queued as they come out.
    pub(super) given: VecDeque<Run>,
    /// Its own decoder's frames and their runs' ends, waiting for the
    /// twin's runs before them to be queued.
    pub(super) held: VecDeque<Out>,
}

impl Runs {
    /// Whether its own decoder decodes alone, none given out.
    pub(super) fn is_empty(&self) -> bool {
        self.given.is_empty()
    }

    /// The run given out last.
    pub(super) fn last(&self) -> Option<Run> {
        self.given.back().copied()
    }

    /// Whether the twin decodes what's given now.
    pub(super) fn at_twin(&self) -> bool {
        self.last().is_some_and(|run| run.twin)
    }

    /// The twin, unless there's none, or it couldn't be had.
    pub(super) fn twin(&self) -> Option<&Twin> {
        self.twin.as_ref()?.as_ref().ok()
    }

    /// Whether the twin couldn't be had, or is gone.
    pub(super) fn is_lost(&self) -> bool {
        matches!(self.twin, Some(Err(())))
    }

    /// Whether the twin is there to decode a run, started with `spawn` for
    /// the first.
    pub(super) fn ready(&mut self, spawn: impl FnOnce() -> Option<Twin>) -> bool {
        match self.twin.get_or_insert_with(|| spawn().ok_or(())) {
            Ok(twin) if twin.is_finished() => {
                self.twin = Some(Err(()));
                false
            }
            Ok(_) => true,
            Err(()) => false,
        }
    }

    /// Let go of the twin, and its decoder: started again for the next run
    /// it's wanted for.
    pub(super) fn let_twin_go(&mut self) {
        if matches!(self.twin, Some(Ok(_))) {
            self.twin = None;
        }
    }

    /// Give out a run, the twin's or its own.
    pub(super) fn start(&mut self, twin: bool) {
        self.given.push_back(Run { twin, open: true });
    }

    /// The run given out last takes no more packets.
    fn close(&mut self) {
        if let Some(run) = self.given.back_mut() {
            run.open = false;
        }
    }

    /// End the twin's run, if that's the one given out last.
    pub(super) fn end_twins(&mut self) {
        if self.last().is_some_and(|run| run.twin && run.open) {
            self.give(Job::End);
            self.close();
        }
    }

    /// End its own decoder's run, its frames all held, if that's the one
    /// given out last.
    pub(super) fn end_own(&mut self) {
        if self.last().is_some_and(|run| !run.twin && run.open) {
            self.close();
            self.held.push_back(Out::Ended);
        }
    }

    /// Give the twin `job`; where it's gone, its own decoder decodes every
    /// run from the next on.
    pub(super) fn give(&mut self, job: Job) {
        if !self.twin().is_some_and(|twin| twin.give(job)) {
            self.twin = Some(Err(()));
        }
    }

    /// Hold a frame of its own decoder's, behind the twin's runs before it.
    pub(super) fn hold(&mut self, frame: frame::Video) {
        self.held.push_back(Out::Frame(frame));
    }

    /// Whether its own run alone is left, none of it held: it decodes
    /// alone from here on.
    pub(super) fn is_own_alone(&self) -> bool {
        self.given.len() == 1
            && self.held.is_empty()
            && self.last().is_some_and(|run| !run.twin && run.open)
    }

    /// Forget the runs given out, and what's held of them.
    pub(super) fn clear(&mut self) {
        self.given.clear();
        self.held.clear();
    }

    /// What's out next of the oldest run given out, which is done with
    /// where that's its end: a twin's that's gone ends with the frames it
    /// had out.
    pub(super) fn take(&mut self) -> Option<Out> {
        let run = *self.given.front()?;
        let out = if run.twin {
            match self.twin() {
                Some(twin) => twin
                    .take()
                    .or_else(|| twin.is_finished().then_some(Out::Ended)),
                None => Some(Out::Ended),
            }
        } else {
            self.held.pop_front()
        };
        if matches!(out, Some(Out::Ended)) {
            self.given.pop_front();
        }
        out
    }

    /// Whether what's given now is taken, where that goes to the twin, if
    /// it's given fewer than `PACKETS_AHEAD` it hasn't started on, or is
    /// held behind its runs, if fewer frames are than the twin decodes
    /// ahead; `None` where its own decoder's frames are queued as they
    /// come out.
    pub(super) fn takes(&self) -> Option<bool> {
        if self.at_twin() {
            // Gone, what it's given is passed over.
            return Some(
                self.twin()
                    .is_none_or(|twin| twin.waiting() < PACKETS_AHEAD),
            );
        }
        if self.given.len() < 2 {
            return None;
        }
        let held = (self.held.iter())
            .filter(|out| matches!(out, Out::Frame(_)))
            .count();
        Some(self.twin().is_none_or(|twin| held < twin.max_ahead()))
    }

    /// Whether every frame of the packets given is out and taken, as far
    /// as the twin lets them out.
    pub(super) fn all_out(&self) -> bool {
        self.held.is_empty()
            && self
                .twin()
                .is_none_or(|twin| !self.given.iter().any(|run| run.twin) || twin.is_idle())
    }
}

#[cfg(test)]
#[path = "tests/runs.rs"]
mod tests;
