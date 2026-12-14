//! Prefetching: filling a player's frame cache around the playhead while
//! it's paused, by a decoder of its own on a thread of its own, decoding
//! on that one thread alone, the file opened again. The frames within a second of the playhead first, those
//! within five next, nearest first; then the keyframes skips land on,
//! outward from it, as many as there's room for. It gives way at once
//! to playback and to a seek the player waits on, and lets go of its
//! decoder once it has nothing to do.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use anyhow::{Result, bail};
use ffmpeg::Packet;
use ffmpeg::format::context::Input;
use ffmpeg_next as ffmpeg;
use parking_lot::{Condvar, Mutex};

use super::demux::packet_time;
use super::pool;
use super::video::{Keeping, Threading, VideoDecoder};
use super::{DecodeOptions, Session, Shared, StreamInfo, open_input};
use crate::media::filtering::SharedFilters;
use crate::media::frame_cache::{FrameCache, Keeper, Made};
use crate::media::picture::{Look, SharedTone};
use crate::media::source::Source;

/// How far around the playhead it fills first, then next, in seconds.
const WINDOWS: [f64; 2] = [1.0, 5.0];
/// How far from the playhead it walks to the keyframes skips land on.
const WALK_REACH: f64 = 30.0;
/// Frames this much nearer the playhead than one the cache refused may
/// still be kept: it ranks them by the millisecond.
const NEARER: f64 = 0.002;
/// `AV_TIME_BASE` as seconds.
const AV_TIME_BASE: f64 = ffmpeg::ffi::AV_TIME_BASE as f64;

/// What to fill the cache around: `time`, where the player's seek
/// numbered `seek` went, on video stream `stream`, its frames made as
/// `made`; where the media `start`s on its streams' timeline, and where
/// it ends, if it's known.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Around {
    pub time: f64,
    /// Whose playhead it is, in the cache.
    pub taker: u64,
    pub seek: u64,
    pub stream: usize,
    pub made: Made,
    pub start: f64,
    pub end: Option<f64>,
}

/// A player's prefetching thread, stopped once this is let go of.
pub struct Prefetch {
    control: Arc<Control>,
}

struct Control {
    wanted: Mutex<Wanted>,
    changed: Condvar,
    stop: AtomicBool,
    /// Whether it decodes now.
    busy: AtomicBool,
    /// How many threads its decoder decodes on, once one's opened.
    #[cfg(test)]
    threads: std::sync::atomic::AtomicI32,
    /// The playhead it last carried a task out around.
    #[cfg(test)]
    decoded_around: Mutex<Option<Around>>,
    /// The playhead it has nothing more to do around, while it has none.
    #[cfg(all(test, target_os = "macos"))]
    done_around: Mutex<Option<Around>>,
    /// The change of what's wanted it has nothing more to do for, while
    /// it waits for the next.
    #[cfg(test)]
    idle_at: Mutex<Option<u64>>,
    /// Rung as it starts and stops decoding, waits, and ends.
    #[cfg(test)]
    news: crate::testing::News,
}

#[derive(Default)]
struct Wanted {
    around: Option<Around>,
    /// Counts each change of what's wanted.
    changes: u64,
}

impl Prefetch {
    /// Prefetch frames of `source` into `cache`, decoded as `options`
    /// say, filtered and converted as its block's `filters` and `tone`
    /// say, once something's wanted.
    pub fn spawn(
        source: Source,
        cache: Arc<FrameCache>,
        options: DecodeOptions,
        (tone, filters): (SharedTone, SharedFilters),
    ) -> Self {
        let control = Arc::new(Control {
            wanted: Mutex::new(Wanted::default()),
            changed: Condvar::new(),
            stop: AtomicBool::new(false),
            busy: AtomicBool::new(false),
            #[cfg(test)]
            threads: std::sync::atomic::AtomicI32::new(0),
            #[cfg(test)]
            decoded_around: Mutex::new(None),
            #[cfg(all(test, target_os = "macos"))]
            done_around: Mutex::new(None),
            #[cfg(test)]
            idle_at: Mutex::new(None),
            #[cfg(test)]
            news: crate::testing::News::default(),
        });
        let thread_control = control.clone();
        let spawned = thread::Builder::new()
            .name(format!("prefetch {}", source.name()))
            .spawn(move || {
                tone.follow();
                filters.follow();
                #[cfg(test)]
                let ending = thread_control.clone();
                Prefetcher::new(source, cache, options, thread_control).run();
                // Its cache let go of.
                #[cfg(test)]
                ending.news.ring();
            });
        if let Err(err) = spawned {
            log::warn!("couldn't start prefetching: {err}");
        }
        Self { control }
    }

    /// Fill the cache around `around` from now on, or nothing.
    pub fn want(&self, around: Option<Around>) {
        let mut wanted = self.control.wanted.lock();
        if wanted.around != around {
            wanted.around = around;
            wanted.changes += 1;
            self.control.changed.notify_all();
        }
    }

    /// What it fills the cache around now.
    #[cfg(test)]
    pub fn wanted(&self) -> Option<Around> {
        self.control.wanted().0
    }

    /// Whether it's decoding now.
    #[cfg(test)]
    pub fn is_busy(&self) -> bool {
        self.control.busy.load(Ordering::Relaxed)
    }

    /// The playhead it last carried a task out around, to the end; none
    /// before any: unlike `is_busy`, it stays once it's done.
    #[cfg(test)]
    pub fn decoded_around(&self) -> Option<Around> {
        *self.control.decoded_around.lock()
    }

    /// The playhead it has nothing more to do around, while it has none.
    #[cfg(all(test, target_os = "macos"))]
    pub fn done_around(&self) -> Option<Around> {
        *self.control.done_around.lock()
    }

    /// How many threads its decoder decoded on, the last it opened; 0
    /// before any.
    #[cfg(test)]
    pub fn threads(&self) -> i32 {
        self.control.threads.load(Ordering::Relaxed)
    }

    /// Wait till `done`, looked at again each time its thread starts or
    /// stops decoding, waits, or ends.
    #[cfg(test)]
    pub fn until(&self, done: impl FnMut() -> bool) {
        self.control.news.until(done);
    }

    /// Wait till it has nothing more to do for what's wanted now.
    #[cfg(test)]
    pub fn until_idle(&self) {
        let control = &self.control;
        control.news.until(|| {
            let changes = control.wanted().1;
            *control.idle_at.lock() == Some(changes)
        });
    }
}

impl Drop for Prefetch {
    fn drop(&mut self) {
        self.control.stop.store(true, Ordering::Relaxed);
        let _wanted = self.control.wanted.lock();
        self.control.changed.notify_all();
    }
}

impl Control {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// What's wanted now, with the count of changes so far.
    fn wanted(&self) -> (Option<Around>, u64) {
        let wanted = self.wanted.lock();
        (wanted.around, wanted.changes)
    }

    /// Wait till what's wanted changes from change `seen`, or it stops.
    fn wait_past(&self, seen: u64) {
        #[cfg(test)]
        {
            *self.idle_at.lock() = Some(seen);
            self.news.ring();
        }
        let mut wanted = self.wanted.lock();
        while wanted.changes == seen && !self.stopped() {
            self.changed.wait(&mut wanted);
        }
        drop(wanted);
        #[cfg(test)]
        {
            *self.idle_at.lock() = None;
        }
    }

    /// Whether it decodes now.
    fn set_busy(&self, busy: bool) {
        self.busy.store(busy, Ordering::Relaxed);
        #[cfg(test)]
        self.news.ring();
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
    fn new(
        source: Source,
        cache: Arc<FrameCache>,
        options: DecodeOptions,
        control: Arc<Control>,
    ) -> Self {
        Self {
            name: source.name(),
            source,
            cache,
            options,
            control,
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
            let (around, changes) = self.control.wanted();
            let Some(around) = around else {
                self.idle(changes);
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
                #[cfg(all(test, target_os = "macos"))]
                {
                    *self.control.done_around.lock() = Some(around);
                }
                self.idle(changes);
                continue;
            };
            #[cfg(all(test, target_os = "macos"))]
            {
                *self.control.done_around.lock() = None;
            }
            if self.failed == Some(around.stream) || self.open(around).is_err() {
                self.failed = Some(around.stream);
                self.idle(changes);
                continue;
            }
            self.control.set_busy(true);
            let went = self.carry_out(task, plan, changes);
            self.control.set_busy(false);
            #[cfg(test)]
            if went != Went::Stopped {
                *self.control.decoded_around.lock() = Some(around);
            }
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

    /// Nothing to do: let go of the decoder and wait for what's wanted to
    /// change from change `seen`.
    fn idle(&mut self, seen: u64) {
        self.work = None;
        self.control.wait_past(seen);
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
        )?
        .with_layers(info, &streams);
        if decoder.has_layers() {
            bail!("Dolby Vision's two layers aren't prefetched");
        }
        #[cfg(test)]
        self.control
            .threads
            .store(decoder.threads(), Ordering::Relaxed);
        self.work = Some(Work {
            time_base: f64::from(info.time_base),
            stream: around.stream,
            input,
            decoder,
            shared: Arc::new(Shared::new(None, 1.0)),
        });
        Ok(())
    }

    fn carry_out(&mut self, task: Task, plan: &Plan, changes: u64) -> Went {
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
        let control = &*self.control;
        // Another playhead within reach of what's filled lets it go on.
        let gone = |range: Option<(f64, f64)>| {
            if control.stopped() {
                return true;
            }
            let (now, seen) = control.wanted();
            seen != changes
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
        gone: impl Fn() -> bool,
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
            let Some(packet) = self.next_packet() else {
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
        gone: impl Fn() -> bool,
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
        gone: impl Fn() -> bool,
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
            match self.next_packet() {
                Some(packet) if packet.is_key() => {
                    let key = packet_time(&packet, self.time_base).map(|time| time - start);
                    return Some(key.map(|key| (packet, key)));
                }
                Some(_) => {}
                None => return Some(None),
            }
        }
    }

    /// The next packet of its stream; none at the end, or on an error.
    fn next_packet(&mut self) -> Option<Packet> {
        loop {
            let mut packet = Packet::empty();
            match packet.read(&mut self.input) {
                Ok(()) if packet.stream() == self.stream => return Some(packet),
                Ok(()) => {}
                Err(_) => return None,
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

#[cfg(test)]
#[path = "tests/prefetch.rs"]
mod tests;
