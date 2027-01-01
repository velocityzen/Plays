//! When the video decoder of a paused player rests.
//!
//! The decode thread owns this. A paused player with nothing to do lets go of
//! its video decoder after a while, to free memory. After a longer while, it
//! also lets go of the frames that it keeps for quick seeks.

use std::time::{Duration, Instant};

use super::decoders::Decoders;
use super::demux::Demuxer;
use super::hooks::Hooks as _;
use super::shared::Shared;

/// How long a paused player's decoder has nothing to do before it rests, how
/// long it rests before the frames kept, to seek onto at once, go too, and
/// how long waking it may take at most: a test has its own.
#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub(super) after: Duration,
    pub(super) pictures_after: Duration,
    pub(super) wake_most: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            after: Duration::from_secs(3),
            pictures_after: Duration::from_secs(60),
            wake_most: Duration::MAX,
        }
    }
}

impl Limits {
    /// Whether waking it, which takes `waking`, is over by half of what the
    /// frames queued last, `lasting`, which play while it wakes: not where
    /// how long it takes isn't known.
    fn wakes_quickly(&self, waking: Option<Duration>, lasting: Duration) -> bool {
        waking.is_some_and(|waking| waking * 2 <= lasting && waking <= self.wake_most)
    }

    /// How long it's paused with nothing to do, not resting, before the frames
    /// kept go all the same.
    fn idle(&self) -> Duration {
        self.after.saturating_add(self.pictures_after)
    }
}

/// How a paused player's decoder that doesn't rest has been: busy, paused
/// with nothing to do since a time, or that long already, its frames kept
/// let go of.
#[derive(Clone, Copy, Default)]
enum Idle {
    #[default]
    Busy,
    Since(Instant),
    LetGo,
}

/// Whether a player's decoder rests.
enum Stage {
    /// It has had nothing to do and could rest since `still`, and nothing to
    /// do, as it could or not, as `idle` says.
    Awake { still: Option<Instant>, idle: Idle },
    /// Its video decoder is let go of till it's woken, `since` then while the
    /// frames kept stay.
    Resting { since: Option<Instant> },
}

impl Default for Stage {
    fn default() -> Self {
        Self::Awake {
            still: None,
            idle: Idle::Busy,
        }
    }
}

/// When a player's decoder rests, as its decode thread goes by.
#[derive(Default)]
pub(super) struct Rest {
    stage: Stage,
    /// It's to stay awake, however long it's paused: its block casts.
    kept_awake: bool,
}

impl Rest {
    /// Whether it rests: not while it follows another player of the file.
    pub(super) fn is_resting(&self) -> bool {
        matches!(self.stage, Stage::Resting { .. })
    }

    /// Have it never rest from now on, or as it does (`Command::StayAwake`).
    pub(super) fn keep_awake(&mut self, awake: bool) {
        self.kept_awake = awake;
    }

    /// Paused with nothing to do, not `busy`, for a while, a file's video
    /// decoder rests till the player seeks, plays or steps, where it wakes
    /// quickly enough to play on from the frames queued meanwhile. Resting
    /// a while longer, the frames kept go too, but those queued: a seek
    /// decodes again from then on.
    pub(super) fn note(
        &mut self,
        busy: bool,
        decoders: &mut Decoders,
        demuxer: &Demuxer,
        shared: &Shared,
    ) {
        let limits = shared.hooks().rest_limits();
        let clock = shared.clock();
        let idle = !busy && !shared.plays();
        // Waking it decodes on to the frame queued last, those queued
        // playing meanwhile: however long, decoded to the end.
        let shown = clock.now();
        let until = shared.queued_until().unwrap_or(shown);
        let waking = shared.hooks().waking(decoders.wake_cost(until));
        let lasting = match waking {
            Some(Duration::ZERO) => Duration::MAX,
            _ => Duration::from_secs_f64((until - shown).max(0.0)),
        };
        let could = idle && decoders.may_rest() && limits.wakes_quickly(waking, lasting);
        let now = shared.time().now();
        if self.rests_now(could, now, limits) {
            decoders.rest(demuxer);
            shared.hooks().resting(true);
        }
        if self.lets_go(idle, now, limits) {
            decoders.let_go_of_kept(shared);
        }
    }

    /// Once a round, at `now`: whether it rests from now on, having been able
    /// to, as it still `could`, for long enough.
    fn rests_now(&mut self, could: bool, now: Instant, limits: Limits) -> bool {
        let Stage::Awake { still, .. } = &mut self.stage else {
            return false;
        };
        if !could || self.kept_awake {
            *still = None;
            return false;
        }
        let since = *still.get_or_insert(now);
        if now.saturating_duration_since(since) < limits.after {
            return false;
        }
        self.stage = Stage::Resting { since: Some(now) };
        true
    }

    /// Whether the frames kept go at `now`, once: having rested long enough,
    /// or, where it doesn't rest, as where waking would be slow or its block
    /// casts, paused with nothing to do, `idle`, as long as both take.
    fn lets_go(&mut self, idle: bool, now: Instant, limits: Limits) -> bool {
        let for_long = |since: Instant, most| now.saturating_duration_since(since) >= most;
        match &mut self.stage {
            Stage::Resting { since } => (since)
                .take_if(|since| for_long(*since, limits.pictures_after))
                .is_some(),
            Stage::Awake { idle: been, .. } => {
                let since = match *been {
                    _ if !idle => {
                        *been = Idle::Busy;
                        return false;
                    }
                    Idle::LetGo => return false,
                    Idle::Since(since) => since,
                    Idle::Busy => now,
                };
                let goes = for_long(since, limits.idle());
                *been = if goes {
                    Idle::LetGo
                } else {
                    Idle::Since(since)
                };
                goes
            }
        }
    }

    /// When it next does something by itself, paused with nothing to do:
    /// rests, lets the frames kept go, or, where it doesn't rest, lets them
    /// go all the same. None once it has all it will till it's busy.
    pub(super) fn due(&self, shared: &Shared) -> Option<Instant> {
        let limits = shared.hooks().rest_limits();
        match self.stage {
            Stage::Resting { since } => since?.checked_add(limits.pictures_after),
            Stage::Awake { still, idle } => {
                let rests = still.and_then(|still| still.checked_add(limits.after));
                let lets_go = match idle {
                    Idle::Since(since) => since.checked_add(limits.idle()),
                    Idle::Busy | Idle::LetGo => None,
                };
                rests.into_iter().chain(lets_go).min()
            }
        }
    }

    /// Its decoders woken, by a seek or a track picked, it's awake.
    pub(super) fn woken(&mut self, decoders: &Decoders, shared: &Shared) {
        if self.is_resting() && !decoders.rests() {
            self.stage = Stage::default();
            shared.hooks().resting(false);
        }
    }
}

#[cfg(test)]
#[path = "tests/rest.rs"]
mod tests;
