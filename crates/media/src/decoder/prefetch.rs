//! Fills the frame cache around the playhead while a player is paused.
//!
//! A separate thread opens the file again and decodes it with its own decoder.
//! It starts with the frames within 1 second of the playhead, and continues
//! with those within 5 seconds, the nearest first. After that, it adds the
//! keyframes that skips land on, from the playhead outward, while there is
//! room.
//!
//! Playback and seeks of the player always come first. When there is nothing
//! left to do, the thread closes its decoder.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use anyhow::{Result, bail};
use ffmpeg::Packet;
use ffmpeg::format::context::Input;
use ffmpeg_next as ffmpeg;

use super::demux::{next_packet_of, packet_time};
use super::hooks::{PrefetchHooked, PrefetchHooks as _, changed};
use super::pool;
use super::video::{Keeping, Threading, VideoDecoder};
use super::{DecodeOptions, Session, Shared, StreamInfo, open_input};
use crate::filtering::SharedFilters;
use crate::frame_cache::{FrameCache, Keeper, Made};
use crate::picture::{Look, SharedTone};
use crate::source::Source;

/// How far around the playhead it fills first, then next, in seconds.
const WINDOWS: [f64; 2] = [1.0, 5.0];
/// How far from the playhead it walks to the keyframes skips land on.
const WALK_REACH: f64 = 30.0;
/// Frames this much nearer the playhead than one the cache refused may
/// still be kept: it ranks them by the millisecond.
const NEARER: f64 = 0.002;
/// `AV_TIME_BASE` as seconds.
const AV_TIME_BASE: f64 = ffmpeg::ffi::AV_TIME_BASE as f64;

/// The position to fill the cache around.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Around {
    /// The media time of the playhead, in seconds.
    pub time: f64,
    /// The number of the player in the cache.
    pub taker: u64,
    /// The serial of the latest seek of the player.
    pub seek: u64,
    /// The index of the video stream.
    pub stream: usize,
    /// How the player makes its frames.
    pub made: Made,
    /// The time in the timestamps of the file where the media starts, in
    /// seconds.
    pub start: f64,
    /// The media time of the end in seconds, or `None` if it is not known.
    pub end: Option<f64>,
}

/// The thread that fills the frame cache for a player. It stops when this
/// value is dropped.
pub struct Prefetch {
    control: Arc<Control>,
    /// Tells the thread what's wanted. It ends the thread's wait as it goes.
    wants: Sender<Option<Around>>,
}

struct Control {
    /// Set as the player lets go of it: gives up a read under way too.
    stop: AtomicBool,
    /// Whether it decodes now.
    busy: AtomicBool,
    /// What a test holds in it and counts.
    hooks: PrefetchHooked,
}

impl Prefetch {
    /// Starts a thread that decodes frames of `source` into `cache`.
    ///
    /// The thread waits until [`want`](Self::want) gives it a position.
    /// `options` says how to decode. `tone` and `filters` are the settings of
    /// the block, so that the frames look the same as those of the player.
    pub fn spawn(
        source: Source,
        cache: Arc<FrameCache>,
        options: DecodeOptions,
        (tone, filters): (SharedTone, SharedFilters),
    ) -> Self {
        let control = Arc::new(Control {
            stop: AtomicBool::new(false),
            busy: AtomicBool::new(false),
            hooks: PrefetchHooked::default(),
        });
        let (wants, told) = mpsc::channel();
        let wanted = Wanted {
            around: None,
            told,
            control: control.clone(),
        };
        let spawned = thread::Builder::new()
            .name(::decoders::thread_name("prefetch", &source.name()))
            .spawn(move || {
                tone.follow();
                filters.follow();
                Prefetcher::new(source, cache, options, wanted).run();
                // Its cache let go of.
                changed();
            });
        if let Err(err) = spawned {
            log::warn!("couldn't start prefetching: {err}");
        }
        Self { control, wants }
    }

    /// Sets the position to fill the cache around. `None` stops the filling.
    pub fn want(&self, around: Option<Around>) {
        self.control.hooks.wanting(around);
        // It's gone where it couldn't start.
        let _ = self.wants.send(around);
    }

    /// Returns `true` if the thread decodes now.
    #[cfg(any(test, feature = "testing", debug_assertions))]
    pub fn is_busy(&self) -> bool {
        self.control.busy.load(Ordering::Relaxed)
    }
}

impl Drop for Prefetch {
    fn drop(&mut self) {
        self.control.stop.store(true, Ordering::Relaxed);
    }
}

impl Control {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// What the thread is told is wanted.
struct Wanted {
    around: Option<Around>,
    told: Receiver<Option<Around>>,
    control: Arc<Control>,
}

impl Wanted {
    /// What's wanted now.
    fn now(&mut self) -> Option<Around> {
        while let Ok(around) = self.told.try_recv() {
            self.take(around);
        }
        self.around
    }

    /// Waits till it's told what's wanted, or it stops.
    fn wait(&mut self) {
        self.control.hooks.idle(true);
        let told = self.told.recv();
        self.control.hooks.idle(false);
        if let Ok(around) = told {
            self.take(around);
        }
    }

    fn take(&mut self, around: Option<Around>) {
        self.around = around;
        self.control.hooks.told();
    }
}

/// What a plan does next.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Task {
    /// Decode the frames from one time to another.
    Fill(f64, f64),
    /// Find the keyframe a seek to the playhead lands on, to walk from.
    Start,
    /// Find the keyframe a seek lands on after this one, or before it.
    Walk { from: f64, forward: bool },
}

/// How a task went.
#[derive(Debug, PartialEq)]
enum Went {
    Done,
    /// What's wanted changed, so it no longer matters.
    Stopped,
    /// At the keyframe found, if there's one.
    Found(Option<f64>),
}

/// Filling around one playhead.
struct Plan {
    around: Around,
    /// How far from the playhead the nearest frame the cache refused for it
    /// is: those as far or further are refused too.
    reach: f64,
    /// The times it's filled, or tried to.
    filled: Vec<(f64, f64)>,
    /// The keyframes walked to, each way, till there are no more; none
    /// before the walk starts.
    walk: Option<[Option<f64>; 2]>,
    /// Which way the walk goes next: forward or back, in turn.
    forward: bool,
}

impl Plan {
    /// What to do next: the gap nearest the playhead within one window,
    /// then the other, nearer than the cache refused, not `tried` for any
    /// playhead nor filled for this one; then the walk, within its reach.
    fn next(&self, cache: &FrameCache, tried: &[(f64, f64)]) -> Option<Task> {
        let Around {
            time, made, end, ..
        } = self.around;
        let untried = |&(a, b): &(f64, f64)| {
            let within = |&(c, d): &(f64, f64)| c <= a && b <= d;
            !tried.iter().any(within) && !self.filled.iter().any(within)
        };
        for window in WINDOWS {
            let to = end.map_or(time + window, |end| (time + window).min(end));
            let gaps = cache.gaps(made, (time - window).max(0.0), to);
            let nearest = gaps
                .into_iter()
                .filter(|&gap| distance(gap, time) + NEARER < self.reach && untried(&gap))
                .min_by(|x, y| distance(*x, time).total_cmp(&distance(*y, time)));
            if let Some((a, b)) = nearest {
                return Some(Task::Fill(a, b));
            }
        }
        let Some([ahead, behind]) = self.walk else {
            return Some(Task::Start);
        };
        let (first, second) = if self.forward {
            ((ahead, true), (behind, false))
        } else {
            ((behind, false), (ahead, true))
        };
        [first, second].into_iter().find_map(|(from, forward)| {
            let from = from.filter(|from| (from - time).abs() < WALK_REACH)?;
            Some(Task::Walk { from, forward })
        })
    }
}

/// How far the times from `a` to `b` are from `time`.
fn distance((a, b): (f64, f64), time: f64) -> f64 {
    if time < a {
        a - time
    } else if time > b {
        time - b
    } else {
        0.0
    }
}

/// The prefetching thread's own.
struct Prefetcher {
    source: Source,
    name: String,
    cache: Arc<FrameCache>,
    options: DecodeOptions,
    wanted: Wanted,
    control: Arc<Control>,
    /// The file opened, and its decoder, while there's something to do.
    work: Option<Work>,
    /// The stream that couldn't be opened, not tried again.
    failed: Option<usize>,
    /// The gaps filled, all it could keep kept: not tried again.
    tried: Tried,
}

/// The gaps filled of a video stream (index), its frames made so.
#[derive(Default)]
struct Tried {
    of: Option<(usize, Made)>,
    gaps: Vec<(f64, f64)>,
}

/// The file opened again, with a decoder for one of its video streams.
struct Work {
    input: Input,
    stream: usize,
    time_base: f64,
    decoder: VideoDecoder,
    /// Takes the decoder's frames, which go to the cache alone.
    shared: Arc<Shared>,
}

impl Prefetcher {
    fn new(source: Source, cache: Arc<FrameCache>, options: DecodeOptions, wanted: Wanted) -> Self {
        Self {
            name: source.name(),
            source,
            cache,
            options,
            control: wanted.control.clone(),
            wanted,
            work: None,
            failed: None,
            tried: Tried::default(),
        }
    }

    fn run(mut self) {
        let mut plan: Option<Plan> = None;
        loop {
            if self.control.stopped() {
                return;
            }
            let Some(around) = self.wanted.now() else {
                self.idle();
                continue;
            };
            if plan.as_ref().is_none_or(|plan| plan.around != around) {
                plan = Some(self.plan(around));
            }
            let plan = plan.as_mut().expect("made just now");
            let key = Some((around.stream, around.made));
            if self.tried.of != key {
                self.tried = Tried {
                    of: key,
                    gaps: Vec::new(),
                };
            }
            let Some(task) = plan.next(&self.cache, &self.tried.gaps) else {
                self.idle();
                continue;
            };
            if self.failed == Some(around.stream) || self.open(around).is_err() {
                self.failed = Some(around.stream);
                self.idle();
                continue;
            }
            self.control.busy.store(true, Ordering::Relaxed);
            let went = self.carry_out(task, plan);
            self.control.busy.store(false, Ordering::Relaxed);
            if went != Went::Stopped {
                self.control.hooks.carried_out(around);
            }
            changed();
            let refused = self.work.as_ref().and_then(Work::refused);
            if let Some(far) = refused {
                plan.reach = plan.reach.min(far);
            }
            match (task, went) {
                (_, Went::Stopped) => {}
                (Task::Fill(a, b), _) => {
                    plan.filled.push((a, b));
                    // All it could keep, kept: for any playhead.
                    if refused.is_none() {
                        self.tried.gaps.push((a, b));
                    }
                }
                (Task::Start, Went::Found(key)) => plan.walk = Some([key, key]),
                (Task::Start, _) => plan.walk = Some([None, None]),
                (Task::Walk { forward, .. }, went) => {
                    let found = match went {
                        Went::Found(found) => found,
                        _ => None,
                    };
                    if let Some(walk) = &mut plan.walk {
                        walk[usize::from(!forward)] = found;
                    }
                    plan.forward = !forward;
                }
            }
        }
    }

    /// A plan for around `around`.
    fn plan(&mut self, around: Around) -> Plan {
        Plan {
            around,
            reach: f64::INFINITY,
            filled: Vec::new(),
            walk: None,
            forward: true,
        }
    }

    /// Nothing to do: let go of the decoder and wait to be told what's
    /// wanted.
    fn idle(&mut self) {
        self.work = None;
        changed();
        self.wanted.wait();
    }

    /// Open the file and a decoder for `around`'s stream, unless they're
    /// open.
    fn open(&mut self, around: Around) -> Result<()> {
        if self
            .work
            .as_ref()
            .is_some_and(|w| w.stream == around.stream)
        {
            return Ok(());
        }
        self.work = None;
        let control = self.control.clone();
        let input = open_input(&self.source, self.options.max_short_side, move || {
            control.stopped()
        })?;
        let streams: Vec<StreamInfo> = input.streams().map(|s| StreamInfo::of(&s)).collect();
        let Some(info) = streams.get(around.stream) else {
            bail!("no stream {}", around.stream);
        };
        let decoder = VideoDecoder::on(
            info,
            self.options.max_short_side,
            self.options.hardware,
            Threading::One,
            &crate::clock::Time::System,
        )?
        .with_layers(info, &streams);
        if decoder.has_layers() {
            bail!("Dolby Vision's two layers aren't prefetched");
        }
        self.control.hooks.decoding_on(decoder.threads());
        self.work = Some(Work {
            time_base: f64::from(info.time_base),
            stream: around.stream,
            input,
            decoder,
            shared: Arc::new(Shared::new(None, 1.0)),
        });
        Ok(())
    }

    fn carry_out(&mut self, task: Task, plan: &Plan) -> Went {
        let around = plan.around;
        let work = self.work.as_mut().expect("opened for it");
        work.decoder.pick = around.made.pick;
        work.decoder.keeping = Some(Keeping {
            cache: self.cache.clone(),
            keeper: Some(Keeper {
                taker: around.taker,
                seek: around.seek,
                around: around.time,
                playing: false,
            }),
            refused: None,
        });
        let (control, wanted) = (&*self.control, &mut self.wanted);
        // Another playhead within reach of what's filled lets it go on.
        let mut gone = |range: Option<(f64, f64)>| {
            control.hooks.decoding();
            if control.stopped() {
                return true;
            }
            let now = wanted.now();
            now != Some(around)
                && !now.zip(range).is_some_and(|(now, (a, b))| {
                    now.made == around.made
                        && now.stream == around.stream
                        && a < now.time + WINDOWS[1]
                        && b > now.time - WINDOWS[1]
                })
        };
        let shared = work.shared.clone();
        let session = Session {
            shared: &shared,
            name: &self.name,
            serial: 1,
            seek_target: None,
            seek_frame: None,
            settled: true,
            scrub: false,
            start_offset: Some(around.start),
            captions_wait: false,
            leads: false,
            converts_apart: false,
        };
        match task {
            Task::Fill(a, b) => work.fill((a, b), around.time, session, || gone(Some((a, b)))),
            Task::Start => {
                let never = |_| false;
                work.keyframe(
                    around.time,
                    None,
                    session,
                    &self.cache,
                    || gone(None),
                    never,
                )
            }
            Task::Walk { from, forward } => {
                // Its frame decoded where the cache may take it.
                let near = |key: f64| (key - around.time).abs() + NEARER < plan.reach;
                let cache = &self.cache;
                work.keyframe(from, Some(forward), session, cache, || gone(None), near)
            }
        }
    }
}

impl Work {
    /// Decode the frames from `a` to `b`, for the cache, from the keyframe
    /// before `a`, till `gone` says to stop, or the cache takes no more of
    /// them past the playhead at `around`: before it, those nearer it may
    /// yet push out those further.
    fn fill(
        &mut self,
        (a, b): (f64, f64),
        around: f64,
        mut session: Session,
        mut gone: impl FnMut() -> bool,
    ) -> Went {
        self.decoder.reset();
        let at = target(a, session.start_offset());
        if let Err(err) = self.input.seek(at, ..at) {
            log::debug!("{}: prefetching from {a:.2}s: {err}", session.name);
            return Went::Done;
        }
        session.seek_target = Some(a);
        // Decoded from the first keyframe read, as a seek's frames are.
        let mut keyed = false;
        loop {
            if gone() {
                return Went::Stopped;
            }
            let Some(packet) = next_packet_of(&mut self.input, self.stream) else {
                self.finish(&session);
                return Went::Done;
            };
            keyed |= packet.is_key();
            if !keyed {
                continue;
            }
            let _room = pool::global().admit();
            self.decoder.decode(&packet, &session);
            let at = self.decoder.position();
            // Past the playhead, each frame's further than the last.
            if self.refused().is_some() && at.is_some_and(|at| at >= around) {
                return Went::Done;
            }
            if at.is_some_and(|at| at >= b) {
                return Went::Done;
            }
        }
    }

    /// Find the keyframe a seek lands on: before `from`, or after it
    /// `forward`, or, with no way, at it, and decode it alone where it's
    /// not kept and `near` enough to the playhead for the cache to take
    /// it. Each found is noted with the one walked from; none after it, as
    /// an infinite one, a skip past it decoding on to where it's asked to,
    /// as the demuxer's does.
    fn keyframe(
        &mut self,
        from: f64,
        forward: Option<bool>,
        session: Session,
        cache: &FrameCache,
        gone: impl FnMut() -> bool,
        near: impl Fn(f64) -> bool,
    ) -> Went {
        let start = session.start_offset();
        let made = self.made();
        let (packet, key) = match self.key_packet(from, forward, start, gone) {
            None => return Went::Stopped,
            Some(Some((packet, key)))
                if forward.is_none_or(|forward| (key > from) == forward && key != from) =>
            {
                (packet, key)
            }
            Some(_) => {
                if forward == Some(true) {
                    cache.keyframe(made, from, Some(f64::INFINITY));
                }
                return Went::Found(None);
            }
        };
        match forward {
            Some(true) => cache.keyframe(made, from, Some(key)),
            Some(false) => cache.keyframe(made, key, Some(from)),
            None => cache.keyframe(made, key, None),
        }
        if forward.is_some() && near(key) && !cache.has(made, key) {
            self.decoder.reset();
            let _room = pool::global().admit();
            self.decoder.decode(&packet, &session);
            self.finish(&session);
        }
        Went::Found(Some(key))
    }

    /// The keyframe a seek from `from` lands on, `forward` or back, or
    /// with no way at it, and its time on the media's timeline, which
    /// `start`s so on its streams'; none where the seek fails, or there's
    /// none. None at all once `gone` says to stop.
    fn key_packet(
        &mut self,
        from: f64,
        forward: Option<bool>,
        start: f64,
        mut gone: impl FnMut() -> bool,
    ) -> Option<Option<(Packet, f64)>> {
        let at = target(from, start);
        // Past it by more than a tick of the stream's, which the seek
        // rounds to: by a microsecond, it lands on it again.
        let past = (1.5 * self.time_base * AV_TIME_BASE).ceil().max(1.0) as i64;
        let sought = match forward {
            Some(true) => self.input.seek(at + past, at + past..),
            Some(false) => self.input.seek(at - past, ..at - past),
            None => self.input.seek(at, ..at),
        };
        if sought.is_err() {
            return Some(None);
        }
        loop {
            if gone() {
                return None;
            }
            match next_packet_of(&mut self.input, self.stream) {
                Some(packet) if packet.is_key() => {
                    let key = packet_time(&packet, self.time_base).map(|time| time - start);
                    return Some(key.map(|key| (packet, key)));
                }
                Some(_) => {}
                None => return Some(None),
            }
        }
    }

    /// Take what the decoder holds: its frames have nowhere to wait.
    fn finish(&mut self, session: &Session) {
        self.decoder.finish(session);
    }

    /// How far the nearest frame of the task's the cache refused is from
    /// the playhead, if it refused one.
    fn refused(&self) -> Option<f64> {
        self.decoder.keeping.as_ref().and_then(|k| k.refused)
    }

    /// How the frames it decodes now are made.
    fn made(&self) -> Made {
        Made {
            pick: self.decoder.pick,
            look: Look::now(),
        }
    }
}

/// `time` on the media's timeline, of which `start` is where it starts on
/// its streams', in `AV_TIME_BASE` units.
pub(super) fn target(time: f64, start: f64) -> i64 {
    ((time + start).max(0.0) * AV_TIME_BASE) as i64
}

#[cfg(any(test, feature = "testing"))]
#[path = "tests/prefetch_hooks.rs"]
pub(super) mod hooks;

#[cfg(test)]
#[path = "tests/prefetch.rs"]
mod tests;
