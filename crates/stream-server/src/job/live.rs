//! The HLS segments of a live stream.
//!
//! One job starts with the first request, cuts segments of about the same
//! length, and keeps the last few.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::Instant;

use network::clock::Clock;

use network::lock;

use super::pipeline::{Pipeline, read_through};
use super::{AHEAD, Broken, EPSILON, Keys, Media, Out, REACH, Start, WAIT, hand_over, wait_until};
use crate::Error;
use crate::segments::{Domain, LONGEST_COPIED};
use crate::sync;

/// Segments a live playlist lists, and how many more are kept for players
/// a little behind.
const LIVE_WINDOW: usize = 6;
const LIVE_KEPT: usize = 10;
/// The most bytes of packets a live segment holds: one is cut wherever
/// the next would take it past this.
const MAX_BYTES: usize = 64 << 20;

/// The function that makes the segments of a live stream: `make_live`.
type MakeLive =
    fn(&Media, &Arc<AtomicBool>, &mut dyn FnMut(LiveProduct) -> bool) -> Result<(), Error>;

/// The HLS segments of a live stream.
///
/// One job makes them, from the position of the stream at the first request.
/// Only the last few segments are kept. A source of unknown length that is not
/// live is read no faster than the device plays it: a few segments past the
/// last one that the device asked for.
pub(crate) struct Live {
    media: Arc<Media>,
    make: MakeLive,
    paced: bool,
    state: Mutex<LiveState>,
    changed: Condvar,
    /// What a request's `WAIT` is timed by.
    clock: Clock,
}

#[derive(Default)]
struct LiveState {
    init: Option<Arc<Vec<u8>>>,
    segments: VecDeque<LiveSegment>,
    next_sequence: usize,
    /// One past the last segment asked for.
    wanted: usize,
    stage: Stage,
    stop: Arc<AtomicBool>,
    /// How many times a request has waited, for the tests to see.
    #[cfg(test)]
    waits: usize,
}

/// How far the job of a live stream is.
#[derive(Default, PartialEq, Eq, Debug)]
enum Stage {
    /// None has started: the first request starts it.
    #[default]
    Idle,
    Making,
    /// Paced, it waits for the device to ask for more, having made `AHEAD`
    /// past the last it asked for.
    Holding,
    Ended,
    /// It ended, and why.
    Failed(String),
    /// Let go of: nothing more is made, nor kept.
    Closed,
}

impl Stage {
    /// Whether nothing more is to come.
    fn is_over(&self) -> bool {
        matches!(self, Self::Ended | Self::Failed(_) | Self::Closed)
    }

    fn is_running(&self) -> bool {
        matches!(self, Self::Making | Self::Holding)
    }
}

pub(crate) struct LiveSegment {
    pub sequence: usize,
    pub duration: f64,
    pub bytes: Arc<Vec<u8>>,
}

/// A live playlist's segments: their sequence numbers and lengths.
pub(crate) struct LiveWindow {
    pub segments: Vec<(usize, f64)>,
    pub ended: bool,
}

impl Live {
    /// Creates the segments of a live stream.
    ///
    /// The job starts with the first request.
    pub fn new(media: Arc<Media>) -> Arc<Self> {
        Self::made_by(media, make_live)
    }

    fn made_by(media: Arc<Media>, make: MakeLive) -> Arc<Self> {
        Self::timed_by(media, make, Clock::system())
    }

    /// Made by `make`, its requests timed by `clock`.
    fn timed_by(media: Arc<Media>, make: MakeLive, clock: Clock) -> Arc<Self> {
        Arc::new(Self {
            paced: !media.source.is_live(),
            media,
            make,
            state: Mutex::default(),
            changed: Condvar::new(),
            clock,
        })
    }

    /// Returns the segments for the playlist, and waits until there are at
    /// least two.
    ///
    /// # Errors
    ///
    /// Returns an error if the job fails before the first segment, or if the
    /// wait takes longer than 60 seconds.
    pub fn window(self: &Arc<Self>) -> Result<LiveWindow, Error> {
        let deadline = self.clock.now() + WAIT;
        let mut state = lock(&self.state);
        self.run_if_idle(&mut state);
        loop {
            if state.segments.len() >= 2 || state.stage.is_over() {
                if state.segments.is_empty()
                    && let Stage::Failed(why) = &state.stage
                {
                    return Err(Error::Source(why.clone()));
                }
                let first = state.segments.len().saturating_sub(LIVE_WINDOW);
                return Ok(LiveWindow {
                    segments: state
                        .segments
                        .iter()
                        .skip(first)
                        .map(|segment| (segment.sequence, segment.duration))
                        .collect(),
                    ended: state.stage.is_over(),
                });
            }
            state = self.wait(state, deadline)?;
        }
    }

    /// Returns the init segment, and waits until it exists.
    ///
    /// The init segment is the header of fragmented MP4, which a device needs
    /// before the first segment.
    ///
    /// # Errors
    ///
    /// Returns an error if the job fails or ends, or if the wait takes longer
    /// than 60 seconds.
    pub fn init(self: &Arc<Self>) -> Result<Arc<Vec<u8>>, Error> {
        let deadline = self.clock.now() + WAIT;
        let mut state = lock(&self.state);
        self.run_if_idle(&mut state);
        loop {
            if let Some(init) = &state.init {
                return Ok(Arc::clone(init));
            }
            match &state.stage {
                Stage::Failed(why) => return Err(Error::Source(why.clone())),
                stage if stage.is_over() => return Err(Error::Source("the stream ended".into())),
                _ => {}
            }
            state = self.wait(state, deadline)?;
        }
    }

    /// Returns the init segment if it exists, without a wait and without a new
    /// job.
    pub fn made_init(&self) -> Option<Arc<Vec<u8>>> {
        lock(&self.state).init.clone()
    }

    /// Returns `true` if the job runs now.
    pub fn running(&self) -> bool {
        lock(&self.state).stage.is_running()
    }

    /// Returns a segment if it exists, without a wait and without a new job.
    pub fn made(&self, sequence: usize) -> Option<Arc<Vec<u8>>> {
        let state = lock(&self.state);
        let segment = state.segments.iter().find(|s| s.sequence == sequence)?;
        Some(Arc::clone(&segment.bytes))
    }

    /// Returns a segment, and waits until it exists.
    ///
    /// # Errors
    ///
    /// Returns an error if the segment is too old or too far ahead. Also
    /// returns an error if the job ended, or if the wait takes longer than 60
    /// seconds.
    pub fn segment(self: &Arc<Self>, sequence: usize) -> Result<Arc<Vec<u8>>, Error> {
        let deadline = self.clock.now() + WAIT;
        let mut state = lock(&self.state);
        self.run_if_idle(&mut state);
        if sequence >= state.wanted && sequence <= state.next_sequence + REACH {
            state.wanted = sequence + 1;
            self.changed.notify_all();
        }
        loop {
            if let Some(segment) = state.segments.iter().find(|s| s.sequence == sequence) {
                return Ok(Arc::clone(&segment.bytes));
            }
            if sequence < state.next_sequence
                || sequence > state.next_sequence + REACH
                || state.stage.is_over()
            {
                return Err(Error::Source(format!("segment {sequence} isn't there")));
            }
            state = self.wait(state, deadline)?;
        }
    }

    /// Stops the job, and removes all segments.
    pub fn close(&self) {
        let mut state = lock(&self.state);
        state.stage = Stage::Closed;
        state.stop.store(true, Ordering::Relaxed);
        state.segments.clear();
        self.changed.notify_all();
    }

    #[cfg_attr(not(test), expect(unused_mut))]
    fn wait<'a>(
        &self,
        mut state: MutexGuard<'a, LiveState>,
        deadline: Instant,
    ) -> Result<MutexGuard<'a, LiveState>, Error> {
        #[cfg(test)]
        {
            state.waits += 1;
        }
        wait_until(
            &self.changed,
            state,
            (deadline, &self.clock),
            "the stream took too long",
        )
    }

    /// How many times a request has waited.
    #[cfg(test)]
    pub(crate) fn waits(&self) -> usize {
        lock(&self.state).waits
    }

    /// Once the job, started, waits for the device to ask for more, how
    /// many segments it has made; none if it ends first. However long
    /// that takes.
    #[cfg(test)]
    pub(crate) fn until_holding(&self) -> Option<usize> {
        // Not as it held before more was asked for, which it has yet to
        // wake to.
        let holding = |state: &LiveState| {
            state.stage == Stage::Holding && state.next_sequence >= state.wanted + AHEAD
        };
        let mut state = lock(&self.state);
        while !holding(&state) && !state.stage.is_over() {
            state = sync::wait(&self.changed, state);
        }
        (!state.stage.is_over()).then_some(state.next_sequence)
    }

    fn run_if_idle(self: &Arc<Self>, state: &mut LiveState) {
        if state.stage != Stage::Idle {
            return;
        }
        state.stage = Stage::Making;
        let live = Arc::clone(self);
        let stop = Arc::clone(&state.stop);
        let spawned = thread::Builder::new()
            .name("stream-server live".into())
            .spawn(move || live.run(&stop));
        if let Err(err) = spawned {
            state.stage = Stage::Failed(format!("can't start the stream: {err}"));
        }
    }

    fn run(&self, stop: &Arc<AtomicBool>) {
        let result = sync::unwound("the live stream", || {
            (self.make)(&self.media, stop, &mut |product| self.store(product))
        });
        let mut state = lock(&self.state);
        state.stage = match (&state.stage, result) {
            (Stage::Closed, _) => Stage::Closed,
            (_, Ok(())) => Stage::Ended,
            (_, Err(err)) => {
                log::warn!("the live stream failed: {err}");
                Stage::Failed(err.to_string())
            }
        };
        self.changed.notify_all();
    }

    /// Keep what the job made, for the device to ask for: whether it's to
    /// go on. Closed, it keeps nothing more, and stops.
    fn store(&self, product: LiveProduct) -> bool {
        let mut state = lock(&self.state);
        if state.stage == Stage::Closed {
            return false;
        }
        match product {
            LiveProduct::Init(bytes) => state.init = Some(Arc::new(bytes)),
            LiveProduct::Segment { duration, bytes } => {
                let sequence = state.next_sequence;
                state.next_sequence += 1;
                state.segments.push_back(LiveSegment {
                    sequence,
                    duration,
                    bytes: Arc::new(bytes),
                });
                while state.segments.len() > LIVE_KEPT {
                    state.segments.pop_front();
                }
                self.changed.notify_all();
                while self.paced
                    && state.stage.is_running()
                    && state.next_sequence >= state.wanted + AHEAD
                {
                    if state.stage == Stage::Making {
                        state.stage = Stage::Holding;
                        self.changed.notify_all();
                    }
                    state = sync::wait(&self.changed, state);
                }
                if state.stage == Stage::Holding {
                    state.stage = Stage::Making;
                }
            }
        }
        self.changed.notify_all();
        state.stage != Stage::Closed
    }
}

enum LiveProduct {
    Init(Vec<u8>),
    Segment { duration: f64, bytes: Vec<u8> },
}

/// Make a live stream's segments, cut at the leading stream's first
/// keyframe a segment's length after the last cut; or, where none comes,
/// at its first packet past the longest copied video's may be, or at any
/// packet that would take one past the most bytes.
fn make_live(
    media: &Media,
    stop: &Arc<AtomicBool>,
    deliver: &mut dyn FnMut(LiveProduct) -> bool,
) -> Result<(), Error> {
    cut_live(media, stop, deliver, MAX_BYTES)
}

/// As `make_live`, each segment holding `most` bytes of packets at most.
fn cut_live(
    media: &Media,
    stop: &Arc<AtomicBool>,
    deliver: &mut dyn FnMut(LiveProduct) -> bool,
    most: usize,
) -> Result<(), Error> {
    let keys = Keys::Every {
        period: media.segment,
        next: None,
    };
    let mut pipeline =
        Pipeline::open(media, Start::Beginning, keys, Domain::Pts, Arc::clone(stop))?;
    let longest = media.segment * LONGEST_COPIED;
    let mut start: Option<f64> = None;
    let mut latest = f64::NEG_INFINITY;
    let mut held: Vec<Out> = Vec::new();
    // The bytes of the packets of the segment being made, held or not.
    let mut bytes = 0;
    let read = read_through(&mut pipeline, stop, Broken::Ends, &mut |pipeline, out| {
        let leader = out.output == 0;
        latest = latest.max(out.time);
        let size = out.packet.size();
        let begun = *start.get_or_insert(out.time);
        let long = out.time - begun;
        let due =
            leader && long >= media.segment - EPSILON && (out.key || long > longest + EPSILON);
        if due || (bytes > 0 && bytes + size > most) {
            let (before, after): (Vec<Out>, Vec<Out>) = held
                .drain(..)
                .partition(|follower| follower.time < out.time);
            for follower in before {
                pipeline.write(follower)?;
            }
            let segment = LiveProduct::Segment {
                duration: long.max(0.0),
                bytes: pipeline.muxer(0)?.cut()?,
            };
            if !hand_over(pipeline.muxer(0)?, segment, LiveProduct::Init, deliver) {
                return Ok(false);
            }
            start = Some(out.time);
            bytes = after.iter().map(|follower| follower.packet.size()).sum();
            for follower in after {
                pipeline.write(follower)?;
            }
        } else if !leader && long >= media.segment - EPSILON {
            bytes += size;
            held.push(out);
            return Ok(true);
        }
        bytes += size;
        pipeline.write(out)?;
        Ok(true)
    })?;
    if !read {
        return Ok(());
    }
    for follower in held {
        pipeline.write(follower)?;
    }
    let bytes = pipeline.muxer(0)?.finish()?;
    let duration = start.map_or(0.0, |begun| (latest - begun).max(0.0));
    let last = LiveProduct::Segment { duration, bytes };
    hand_over(pipeline.muxer(0)?, last, LiveProduct::Init, deliver);
    Ok(())
}

#[cfg(test)]
#[path = "tests/live.rs"]
mod tests;
