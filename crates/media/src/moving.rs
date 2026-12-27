//! The movement of a player's playhead.
//!
//! `Moving` keeps the last seek, scrub or frame step. It also keeps a step and
//! skips that were requested while that movement was not complete, so that
//! they can follow it. A scrub is a seek while the user drags the slider.
//!
//! The methods only change this state. If the player must do something, the
//! method returns it as a `Go` value.
//!
//! The types can only hold valid states. A step is never a scrub, and waiting
//! skips always come after a waiting step.

/// The least skips waiting go on by, in seconds: those that add up to
/// less leave it where it is.
const MIN_SKIP: f64 = 1e-9;

/// How a player's playhead moves.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Moving {
    last: Last,
    /// A step pressed while a seek or step was on its way: where it goes,
    /// once that one's frame shows.
    step: Option<f64>,
    /// Skips pressed while a seek or step was on its way, added up: how far
    /// on from where that one, and the step waiting, land.
    skip: Option<f64>,
}

/// How the playhead last moved.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Last {
    /// A seek, or a step on whose frame shows: what's decoded plays on.
    #[default]
    Seek,
    /// A scrub: whatever it has decoded shows.
    Scrub,
    /// A step on to `to` without a seek, till its frame shows.
    Step { to: f64 },
}

/// What a player does, as a move asks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Go {
    /// Nothing now: it waits for what's on its way, or stays.
    Stay,
    /// Step on to the time without a seek.
    StepOn(f64),
    /// Seek to exactly the time.
    Seek(f64),
    /// Skip on, or back, by the seconds.
    Skip(f64),
}

impl Moving {
    /// Whether the last seek is a scrub: whatever it has decoded shows.
    pub(super) fn is_scrubbing(&self) -> bool {
        self.last == Last::Scrub
    }

    /// Where a step on without a seek goes, till its frame shows.
    pub(super) fn stepping_to(&self) -> Option<f64> {
        match self.last {
            Last::Step { to } => Some(to),
            Last::Seek | Last::Scrub => None,
        }
    }

    /// Whether skips wait for what's on its way.
    pub(super) fn skips_wait(&self) -> bool {
        self.skip.is_some()
    }

    /// Whether nothing moves it but a seek that may be on its way: no
    /// scrub, step or skip.
    pub(super) fn is_still(&self) -> bool {
        self.last == Last::Seek && self.step.is_none() && self.skip.is_none()
    }

    /// Whether it moves on between ticks: a scrub shows what it decodes,
    /// and a step its frame.
    pub(super) fn moves_on(&self) -> bool {
        self.last != Last::Seek || self.step.is_some()
    }

    /// Whether something is on its way, `seeking` whether a seek is.
    pub(super) fn is_on_its_way(&self, seeking: bool) -> bool {
        seeking || self.stepping_to().is_some() || self.step.is_some() || self.skip.is_some()
    }

    /// Where what's on its way goes, while it is, `seeking` whether a seek
    /// is to `position`: the step waiting, else where a step on goes, else
    /// the seek; and on from there by the skips waiting, `within` keeping
    /// it in the media.
    pub(super) fn seeking_to(
        &self,
        seeking: bool,
        position: f64,
        within: impl FnOnce(f64) -> f64,
    ) -> Option<f64> {
        let to = (self.step)
            .or(self.stepping_to())
            .or(seeking.then_some(position));
        match self.skip {
            Some(by) => Some(within(to.unwrap_or(position) + by)),
            None => to,
        }
    }

    /// Whether it was waited on at a tick, `seeking` whether a seek was on
    /// its way as it began: a step waiting goes on at a tick after the one
    /// the frame it waits for shows at.
    pub(super) fn waits(&self, seeking: bool) -> bool {
        seeking || self.stepping_to().is_some()
    }

    /// Set to play: a step on lets go of its frame, playing on.
    pub(super) fn play(&mut self) {
        if let Last::Step { .. } = self.last {
            self.last = Last::Seek;
        }
    }

    /// A seek's on its way: what waited lets go, and a step on, a scrub
    /// still one till the seek says otherwise (`sought`).
    pub(super) fn let_go(&mut self) {
        self.play();
        self.step = None;
        self.skip = None;
    }

    /// A seek was sent, `scrub` whether it's a scrub.
    pub(super) fn sought(&mut self, scrub: bool) {
        self.last = if scrub { Last::Scrub } else { Last::Seek };
    }

    /// Caught up with a live stream's edge: a step waiting lets go, as
    /// where it went is gone.
    pub(super) fn caught_up(&mut self) {
        self.step = None;
    }

    /// The frame a step on goes to shows.
    pub(super) fn stepped(&mut self) {
        self.play();
    }

    /// A step to `to`: `seeking` whether a seek is on its way, `steps_on`
    /// whether it can step on there without one. It waits for what's on
    /// its way, letting go of the skips waiting, as it steps from where
    /// they go; else it steps on, not while scrubbing; else it seeks.
    pub(super) fn step(&mut self, to: f64, seeking: bool, steps_on: bool) -> Go {
        self.skip = None;
        if seeking || self.stepping_to().is_some() {
            self.step = Some(to);
            Go::Stay
        } else {
            self.step_or_seek(to, steps_on)
        }
    }

    /// Step on to `to` where it `steps_on` and isn't scrubbing, else seek:
    /// the skips waiting go on from there.
    fn step_or_seek(&mut self, to: f64, steps_on: bool) -> Go {
        self.step = None;
        if steps_on && !self.is_scrubbing() {
            self.last = Last::Step { to };
            Go::StepOn(to)
        } else {
            Go::Seek(to)
        }
    }

    /// A skip by `by` seconds, `seeking` whether a seek is on its way: it
    /// adds up with those waiting, while something is; else it goes.
    pub(super) fn skip(&mut self, by: f64, seeking: bool) -> Go {
        if self.is_on_its_way(seeking) {
            self.skip = Some(self.skip.unwrap_or(0.0) + by);
            Go::Stay
        } else {
            Go::Skip(by)
        }
    }

    /// What waited that goes now, at a tick, if anything: `waited` whether
    /// it was waited on as the tick began (`waits`), `seeking` whether a
    /// seek is on its way now, `steps_on` whether it can step on to where
    /// the step waiting goes (`next_step`). First the step, then the skips,
    /// from where it goes, once it has: asked again after each goes, with
    /// a seek it sent perhaps on its way.
    pub(super) fn due(&mut self, waited: bool, seeking: bool, steps_on: bool) -> Option<Go> {
        if waited || seeking || self.stepping_to().is_some() {
            return None;
        }
        if let Some(to) = self.step {
            return Some(self.step_or_seek(to, steps_on));
        }
        let by = self.skip.take()?;
        // Back as far as on: none, where a skip back to where it is would
        // go back to the keyframe before.
        Some(if by.abs() > MIN_SKIP {
            Go::Skip(by)
        } else {
            Go::Stay
        })
    }

    /// Where the step waiting goes, to know whether it can step on there.
    pub(super) fn next_step(&self) -> Option<f64> {
        self.step
    }
}

#[cfg(test)]
#[path = "tests/moving.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/moving_properties.rs"]
mod properties;
