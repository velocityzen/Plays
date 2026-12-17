//! A file's HLS segments, made as they are asked for by a job a little
//! ahead of the device, each cut once where it ends is known.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::Instant;

use network::clock::Clock;
use network::lock;

use super::pipeline::{Pipeline, read_through};
use super::{AHEAD, Broken, EPSILON, Keys, Media, Out, REACH, Start, WAIT, hand_over, wait_until};
use crate::Error;
use crate::playlist;
use crate::segments::{Cuts, Domain, Timeline};
use crate::sync;

/// Segments kept behind the last one asked for, for players that ask twice.
const BEHIND: usize = 4;

/// The most bytes of segments kept, as far as those behind the last one
/// asked for go: past it, they go, oldest first, but the one just behind.
/// Those asked for and ahead are kept whatever their size, or they'd be
/// made again. A 4K remux's six seconds can be 75 MB.
const BUDGET: usize = 256 * 1024 * 1024;

/// Whether `out` falls in a segment after `segment`: for the leading
/// stream's keyframes, whether it starts the next one.
fn past(timeline: &Timeline, segment: usize, out: &Out, leader: bool) -> bool {
    let next = segment + 1;
    if next >= timeline.len() {
        return false;
    }
    match (&timeline.keyframes, out.mark) {
        (Some((keys, _)), Some(mark)) if leader => mark >= keys[next],
        _ => out.time >= timeline.start(next) - EPSILON,
    }
}

pub(crate) enum Product {
    Init(Vec<u8>),
    Segment(usize, Vec<u8>),
}

/// Make a file's segments from `from` on, handing each to `deliver`
/// until it says to stop. Each is cut once where it ends is known, waiting
/// for a scan to find it.
fn make_segments(
    media: &Media,
    cuts: &Cuts,
    from: usize,
    stop: &Arc<AtomicBool>,
    deliver: &mut dyn FnMut(Product) -> bool,
) -> Result<(), Error> {
    let mut known = cuts.known();
    if !known.reach(from, stop) {
        return Ok(());
    }
    let timeline = &known.timeline;
    let domain = timeline
        .keyframes
        .as_ref()
        .map_or(Domain::Pts, |(_, domain)| *domain);
    let start = match (&timeline.keyframes, from) {
        (_, 0) => Start::Beginning,
        (Some((keys, _)), _) if timeline.forced(from) => Start::Cut {
            key: keys[from],
            time: timeline.start(from),
        },
        (Some((keys, _)), _) => Start::Key {
            key: keys[from],
            time: timeline.start(from),
        },
        (None, _) => Start::Time(timeline.start(from)),
    };
    let keys = Keys::At(timeline.starts[from + 1..].to_vec(), 0);
    let mut pipeline = Pipeline::open(media, start, keys, domain, Arc::clone(stop))?;
    let mut segment = from;
    let mut held: Vec<Out> = Vec::new();
    // Where `segment` ends is known: `from`'s above, each after it as
    // it's cut.
    let read = read_through(&mut pipeline, stop, Broken::Fails, &mut |pipeline, out| {
        let leader = out.output == 0;
        // At a keyframe, or the frame a segment is cut at between them.
        let cuts = out.key || known.timeline.forced(segment + 1);
        if leader && cuts && past(&known.timeline, segment, &out, true) {
            let bytes = pipeline.muxer.cut()?;
            let cut = Product::Segment(segment, bytes);
            if !hand_over(&mut pipeline.muxer, cut, Product::Init, deliver) {
                return Ok(false);
            }
            segment += 1;
            // A gap in the media leaves segments with nothing in them.
            loop {
                if !known.reach(segment, stop) {
                    return Ok(false);
                }
                if !past(&known.timeline, segment, &out, true) {
                    break;
                }
                if !deliver(Product::Segment(segment, Vec::new())) {
                    return Ok(false);
                }
                segment += 1;
            }
            for follower in held.drain(..) {
                pipeline.write(follower)?;
            }
        } else if !leader && past(&known.timeline, segment, &out, false) {
            // It starts after this segment; it waits for the leading
            // stream's keyframe to cut it.
            held.push(out);
            return Ok(true);
        }
        pipeline.write(out)?;
        Ok(true)
    })?;
    if !read {
        return Ok(());
    }
    for follower in held {
        pipeline.write(follower)?;
    }
    let last = Product::Segment(segment, pipeline.muxer.finish()?);
    if !hand_over(&mut pipeline.muxer, last, Product::Init, deliver) || !known.all(stop) {
        return Ok(());
    }
    // The media ended before the segments the timeline has after this.
    for rest in segment + 1..known.timeline.len() {
        if !deliver(Product::Segment(rest, Vec::new())) {
            break;
        }
    }
    Ok(())
}

/// What makes a file's segments from one on: `make_segments`.
type MakeSegments = fn(
    &Media,
    &Cuts,
    usize,
    &Arc<AtomicBool>,
    &mut dyn FnMut(Product) -> bool,
) -> Result<(), Error>;

/// A file's HLS segments, made as they are asked for.
pub(crate) struct Vod {
    media: Arc<Media>,
    cuts: Arc<Cuts>,
    make: MakeSegments,
    /// `BUDGET`, but in tests.
    budget: usize,
    /// The media playlist and the subtitles', made once they list every
    /// segment.
    playlist: OnceLock<Arc<Vec<u8>>>,
    subtitles: OnceLock<Arc<Vec<u8>>>,
    state: Mutex<VodState>,
    changed: Condvar,
    /// What a request's `WAIT` is timed by.
    clock: Clock,
    /// Rung as a request waits, for the tests to see.
    #[cfg(test)]
    waiting: Condvar,
}

#[derive(Default)]
struct VodState {
    init: Option<Arc<Vec<u8>>>,
    segments: BTreeMap<usize, Arc<Vec<u8>>>,
    job: Option<Running>,
    /// The last segment asked for.
    wanted: usize,
    /// Jobs started so far, each one's id.
    jobs: u64,
    /// The last job that failed, and why.
    failure: Option<(u64, String)>,
    closed: bool,
    /// How many requests wait for a segment or the init segment.
    asking: usize,
    /// Whether the device plays another version, the job kept till no
    /// request waits on it.
    resting: bool,
    /// How many times a request has waited, for the tests to see.
    #[cfg(test)]
    waits: usize,
}

struct Running {
    id: u64,
    /// Where it started, for the tests to see.
    #[cfg(test)]
    from: usize,
    next: usize,
    stop: Arc<AtomicBool>,
}

impl Vod {
    pub fn new(media: Arc<Media>, cuts: Arc<Cuts>) -> Arc<Self> {
        Self::made_by(media, cuts, make_segments)
    }

    fn made_by(media: Arc<Media>, cuts: Arc<Cuts>, make: MakeSegments) -> Arc<Self> {
        Self::made_within(media, cuts, make, BUDGET)
    }

    /// Made by `make`, keeping `budget` bytes of segments as `BUDGET` says.
    fn made_within(
        media: Arc<Media>,
        cuts: Arc<Cuts>,
        make: MakeSegments,
        budget: usize,
    ) -> Arc<Self> {
        Self::timed_within(media, cuts, make, budget, Clock::system())
    }

    /// As `made_within`, its requests timed by `clock`.
    fn timed_within(
        media: Arc<Media>,
        cuts: Arc<Cuts>,
        make: MakeSegments,
        budget: usize,
        clock: Clock,
    ) -> Arc<Self> {
        Arc::new(Self {
            media,
            cuts,
            make,
            budget,
            playlist: OnceLock::new(),
            subtitles: OnceLock::new(),
            state: Mutex::default(),
            changed: Condvar::new(),
            clock,
            #[cfg(test)]
            waiting: Condvar::new(),
        })
    }

    pub fn cuts(&self) -> &Cuts {
        &self.cuts
    }

    /// The media playlist, and whether it's its last, listing every
    /// segment: that one's made once.
    pub fn playlist(&self) -> (Arc<Vec<u8>>, bool) {
        let kind = self.media.kind;
        self.listing(&self.playlist, |timeline, extent| {
            playlist::vod(timeline, extent, kind)
        })
    }

    /// The subtitles' playlist, a WebVTT file for each segment, as the
    /// media playlist is.
    pub fn subtitles_playlist(&self) -> (Arc<Vec<u8>>, bool) {
        self.listing(&self.subtitles, playlist::subtitles)
    }

    /// A playlist `list` makes, kept in `last` once it lists every segment.
    fn listing(
        &self,
        last: &OnceLock<Arc<Vec<u8>>>,
        list: impl FnOnce(&Timeline, playlist::Extent) -> String,
    ) -> (Arc<Vec<u8>>, bool) {
        if let Some(made) = last.get() {
            return (Arc::clone(made), true);
        }
        self.cuts.read(|timeline, extent| {
            let made = Arc::new(list(timeline, extent).into_bytes());
            if extent.last() {
                (Arc::clone(last.get_or_init(|| made)), true)
            } else {
                (made, false)
            }
        })
    }

    /// The init segment, for MP4 segments.
    pub fn init(self: &Arc<Self>) -> Result<Arc<Vec<u8>>, Error> {
        self.asked(|| self.wait_for_init())
    }

    fn wait_for_init(self: &Arc<Self>) -> Result<Arc<Vec<u8>>, Error> {
        let deadline = self.clock.now() + WAIT;
        let mut state = lock(&self.state);
        let mut mine = None;
        loop {
            if let Some(init) = &state.init {
                return Ok(Arc::clone(init));
            }
            if state.closed {
                return Err(Error::Source("the cast has ended".into()));
            }
            if state.job.is_none() {
                if let Some(err) = failed(&state, mine) {
                    return Err(err);
                }
                if mine.is_some() {
                    return Err(Error::Mux("the init segment wasn't made".into()));
                }
                let from = state.wanted;
                mine = Some(self.start(&mut state, from));
            }
            state = self.wait(state, deadline)?;
        }
    }

    /// The init segment, if it's made: asking so, as a HEAD does, makes
    /// nothing, and starts no job.
    pub fn made_init(&self) -> Option<Arc<Vec<u8>>> {
        lock(&self.state).init.clone()
    }

    /// Whether a job makes its segments now.
    pub fn running(&self) -> bool {
        lock(&self.state).job.is_some()
    }

    /// Segment `segment`, if it's made and kept: asking so, as a HEAD
    /// does, makes nothing, and moves nothing to where it is.
    pub fn made(&self, segment: usize) -> Option<Arc<Vec<u8>>> {
        lock(&self.state).segments.get(&segment).cloned()
    }

    /// Segment `segment`, made now if it isn't already.
    pub fn segment(self: &Arc<Self>, segment: usize) -> Result<Arc<Vec<u8>>, Error> {
        self.asked(|| self.wait_for(segment))
    }

    /// What `ask` answers, a request waiting on this version as it does:
    /// a device asking for it plays it. Once none waits, a version the
    /// device moved from while one did has its job stopped.
    fn asked<T>(&self, ask: impl FnOnce() -> T) -> T {
        {
            let mut state = lock(&self.state);
            state.asking += 1;
            state.resting = false;
        }
        let answer = ask();
        let mut state = lock(&self.state);
        state.asking -= 1;
        if state.asking == 0 && state.resting {
            state.resting = false;
            self.stop(&mut state);
        }
        answer
    }

    fn wait_for(self: &Arc<Self>, segment: usize) -> Result<Arc<Vec<u8>>, Error> {
        let deadline = self.clock.now() + WAIT;
        let mut state = lock(&self.state);
        state.wanted = segment;
        self.changed.notify_all();
        let mut mine = None;
        let mut started = 0;
        loop {
            if let Some(bytes) = state.segments.get(&segment) {
                return Ok(Arc::clone(bytes));
            }
            if state.closed {
                return Err(Error::Source("the cast has ended".into()));
            }
            // Not one the job made already, which isn't kept or it'd be
            // had: the job doesn't make it again.
            let coming = state
                .job
                .as_ref()
                .is_some_and(|job| job.next <= segment && segment <= job.next + REACH);
            if !coming {
                if let Some(err) = failed(&state, mine) {
                    return Err(err);
                }
                // Asked for elsewhere since, as when the device seeks,
                // having let go of this: the job there goes on.
                if state.wanted != segment {
                    return Err(Error::Source(format!(
                        "segment {segment} is no longer wanted"
                    )));
                }
                if started == 2 {
                    return Err(Error::Mux(format!("segment {segment} wasn't made")));
                }
                mine = Some(self.start(&mut state, segment));
                started += 1;
            }
            state = self.wait(state, deadline)?;
        }
    }

    /// The last segment asked for.
    pub fn wanted(&self) -> usize {
        lock(&self.state).wanted
    }

    /// Have its first job start at `segment`, where none's started yet:
    /// a version the device moves to, from where it played another.
    pub fn start_near(&self, segment: usize) {
        let mut state = lock(&self.state);
        if state.jobs == 0 {
            state.wanted = segment;
        }
    }

    /// Stop making segments, as the device plays another version: a
    /// request makes them again. A request still waiting is answered
    /// first, by the job it waits on: a device moving between versions as
    /// fast as its network changes may still want it, and takes a failed
    /// one as a version it can't play.
    pub fn rest(&self) {
        let mut state = lock(&self.state);
        if state.asking > 0 {
            state.resting = true;
        } else {
            self.stop(&mut state);
        }
    }

    /// Stop its job, if one runs.
    fn stop(&self, state: &mut VodState) {
        if let Some(job) = state.job.take() {
            self.cuts.stop(&job.stop);
            self.changed.notify_all();
        }
    }

    /// Stop making segments, for good.
    pub fn close(&self) {
        self.cuts.close();
        let mut state = lock(&self.state);
        state.closed = true;
        self.stop(&mut state);
        state.segments.clear();
        self.changed.notify_all();
    }

    /// How many times a request has waited.
    #[cfg(test)]
    pub(crate) fn waits(&self) -> usize {
        lock(&self.state).waits
    }

    #[cfg_attr(not(test), expect(unused_mut))]
    fn wait<'a>(
        &self,
        mut state: MutexGuard<'a, VodState>,
        deadline: Instant,
    ) -> Result<MutexGuard<'a, VodState>, Error> {
        #[cfg(test)]
        {
            state.waits += 1;
            self.waiting.notify_all();
        }
        wait_until(
            &self.changed,
            state,
            (deadline, &self.clock),
            "making the segment took too long",
        )
    }

    /// Start a job making segments from `from`, stopping the one before.
    fn start(self: &Arc<Self>, state: &mut VodState, from: usize) -> u64 {
        if let Some(job) = state.job.take() {
            self.cuts.stop(&job.stop);
        }
        state.jobs += 1;
        let id = state.jobs;
        let stop = Arc::new(AtomicBool::new(false));
        state.job = Some(Running {
            id,
            #[cfg(test)]
            from,
            next: from,
            stop: Arc::clone(&stop),
        });
        let vod = Arc::clone(self);
        let spawned = thread::Builder::new()
            .name("stream-server segments".into())
            .spawn(move || vod.run(id, from, &stop));
        if let Err(err) = spawned {
            state.job = None;
            state.failure = Some((id, format!("can't start making segments: {err}")));
        }
        self.changed.notify_all();
        id
    }

    fn run(&self, id: u64, from: usize, stop: &Arc<AtomicBool>) {
        let result = sync::unwound("making segments", || {
            (self.make)(&self.media, &self.cuts, from, stop, &mut |product| {
                self.store(id, stop, product)
            })
        });
        let mut state = lock(&self.state);
        if let Err(err) = result
            && !stop.load(Ordering::Relaxed)
        {
            log::warn!("making segments from {from} failed: {err}");
            state.failure = Some((id, err.to_string()));
        }
        if state.job.as_ref().is_some_and(|job| job.id == id) {
            state.job = None;
        }
        self.changed.notify_all();
    }

    /// Keep what a job made; then, with a segment, wait while the job is
    /// far enough ahead. False when the job is to stop.
    fn store(&self, id: u64, stop: &AtomicBool, product: Product) -> bool {
        let mut state = lock(&self.state);
        if stop.load(Ordering::Relaxed) || state.closed {
            return false;
        }
        match product {
            Product::Init(bytes) => {
                state.init.get_or_insert_with(|| Arc::new(bytes));
            }
            Product::Segment(segment, bytes) => {
                state.segments.insert(segment, Arc::new(bytes));
                if let Some(job) = state.job.as_mut().filter(|job| job.id == id) {
                    job.next = segment + 1;
                }
                let low = state.wanted.saturating_sub(BEHIND);
                let high = state.wanted + AHEAD + REACH + 1;
                state
                    .segments
                    .retain(|kept, _| (low..=high).contains(kept) || *kept == segment);
                self.within_budget(&mut state, segment);
                self.changed.notify_all();
                while !stop.load(Ordering::Relaxed)
                    && !state.closed
                    && segment + 1 > state.wanted + AHEAD
                {
                    state = sync::wait(&self.changed, state);
                }
            }
        }
        self.changed.notify_all();
        !stop.load(Ordering::Relaxed) && !state.closed
    }
}

impl Vod {
    /// Let go of the segments behind the one asked for, oldest first, while
    /// those kept come to more than the budget: but the one just behind,
    /// and `made`, which a request may be waiting for.
    fn within_budget(&self, state: &mut VodState, made: usize) {
        let mut kept: usize = state.segments.values().map(|bytes| bytes.len()).sum();
        let behind: Vec<usize> = state
            .segments
            .range(..state.wanted.saturating_sub(1))
            .map(|(&segment, _)| segment)
            .filter(|&segment| segment != made)
            .collect();
        for segment in behind {
            if kept <= self.budget {
                break;
            }
            kept -= state
                .segments
                .remove(&segment)
                .map_or(0, |bytes| bytes.len());
        }
    }
}

/// Why the job a request started failed, if it did.
fn failed(state: &VodState, mine: Option<u64>) -> Option<Error> {
    match (&state.failure, mine) {
        (Some((id, why)), Some(mine)) if *id == mine => Some(Error::Source(why.clone())),
        _ => None,
    }
}

#[cfg(test)]
#[path = "tests/vod.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/vod_hardware.rs"]
mod hardware;

#[cfg(test)]
#[path = "bench/vod.rs"]
mod bench;
