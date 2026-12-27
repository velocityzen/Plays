//! The HLS segments of a file.
//!
//! A job makes the segments, and works a little ahead of the device. A cast
//! can have more than one version of the video, with different bit rates.
//! After the device changes to another version, one job makes both versions
//! for some segments. The device can then go back without a delay.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, Weak};
use std::thread;
use std::time::Instant;

use network::clock::Clock;
use network::lock;

use super::pipeline::{Pipeline, read_through};
use super::{
    AHEAD, Broken, EPSILON, Keys, Media, OVERLAP, Out, REACH, Start, WAIT, hand_over, wait_until,
};
use crate::Error;
use crate::playlist;
use crate::segments::{Cuts, Domain, Known, LONGEST_COPIED, Timeline};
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
    /// The version can't be made with the others a job makes, and why.
    Failed(Error),
}

/// A version of the video a job makes: of `media`, from segment `from` on,
/// each segment handed to `deliver` till it says to stop, or `stop` is set.
pub(crate) struct Making<'a> {
    pub media: &'a Media,
    pub from: usize,
    pub stop: &'a AtomicBool,
    pub deliver: &'a mut dyn FnMut(Product) -> bool,
}

/// Where a job making segments from `from` of `timeline` starts reading.
fn start_of(timeline: &Timeline, from: usize) -> Start {
    match (&timeline.keyframes, from) {
        (_, 0) => Start::Beginning,
        (Some((keys, _)), _) if timeline.forced(from) => Start::Cut {
            key: keys[from],
            time: timeline.start(from),
        },
        (Some((keys, Domain::Listed)), _) => Start::Segment {
            key: keys[from],
            time: timeline.start(from),
            at: timeline.start(from) - timeline.start(0),
        },
        (Some((keys, _)), _) => Start::Key {
            key: keys[from],
            time: timeline.start(from),
        },
        (None, _) => Start::Time(timeline.start(from)),
    }
}

/// Where re-encoded video made from segment `from` of `timeline` gets
/// keyframes: where each segment after it starts.
fn keys_from(timeline: &Timeline, from: usize) -> Keys {
    Keys::At(timeline.starts[from + 1..].to_vec(), 0)
}

/// What a job has cut of a version: the segment it makes, and the sound
/// held for those after it.
struct Cutting {
    segment: usize,
    held: VecDeque<Out>,
    /// Whether `segment` has anything in it.
    written: bool,
}

/// What comes of ending a segment.
enum Ended {
    /// The next is made.
    Next,
    /// No more of its version is asked for.
    Version,
    /// The job is stopped.
    Job,
}

impl Cutting {
    /// A version made from segment `from` on: the first is cut whatever is
    /// in it, MP4's init segment with it.
    fn from(from: usize) -> Self {
        Self {
            segment: from,
            held: VecDeque::new(),
            written: true,
        }
    }

    fn write(&mut self, pipeline: &mut Pipeline, out: Out) -> Result<(), Error> {
        self.written = true;
        pipeline.write(out)
    }

    /// End the segment made, hand it over as `making` says, and start the
    /// next, once where that ends is known, with the sound held for it.
    fn end(
        &mut self,
        (pipeline, version): (&mut Pipeline, usize),
        known: &mut Known<'_>,
        stop: &AtomicBool,
        making: &mut Making<'_>,
    ) -> Result<Ended, Error> {
        let muxer = pipeline.muxer(version)?;
        let bytes = if self.written {
            muxer.cut()?
        } else {
            Vec::new()
        };
        let cut = Product::Segment(self.segment, bytes);
        if !hand_over(muxer, cut, Product::Init, making.deliver) {
            pipeline.end(version);
            return Ok(Ended::Version);
        }
        self.segment += 1;
        self.written = false;
        if !known.reach(self.segment, stop) {
            return Ok(Ended::Job);
        }
        while let Some(follower) = self.held.pop_front() {
            if past(&known.timeline, self.segment, &follower, false) {
                self.held.push_front(follower);
                break;
            }
            self.write(pipeline, follower)?;
        }
        Ok(Ended::Next)
    }
}

/// Make a file's segments from `from` on, handing each to `deliver`
/// until it says to stop: `make_versions` of one version.
#[cfg(test)]
fn make_segments(
    media: &Media,
    cuts: &Cuts,
    from: usize,
    stop: &Arc<AtomicBool>,
    deliver: &mut dyn FnMut(Product) -> bool,
) -> Result<(), Error> {
    let mut making = [Making {
        media,
        from,
        stop,
        deliver,
    }];
    make_versions(cuts, stop, &mut making)
}

/// Make the segments of each version of `makings` from where it says on,
/// with one read of the source, each version's video re-encoded from one
/// decode: the first's from where it starts; one after it from where it
/// starts, if where that is is known and it can be made with the first,
/// else not at all, which it's told. Each is cut once where it ends is
/// known, waiting for a scan to find it, as its picture gets there; or, as
/// that stands still or has ended, as its sound is `LONGEST_COPIED`
/// segments past it. It stops once no version is made, or `stop` is set.
fn make_versions(
    cuts: &Cuts,
    stop: &Arc<AtomicBool>,
    makings: &mut [Making<'_>],
) -> Result<(), Error> {
    let Some(first) = makings.first() else {
        return Ok(());
    };
    let mut known = cuts.known();
    if !known.reach(first.from, stop) {
        return Ok(());
    }
    let timeline = &known.timeline;
    let domain = timeline
        .keyframes
        .as_ref()
        .map_or(Domain::Pts, |(_, domain)| *domain);
    let start = start_of(timeline, first.from);
    let keys = keys_from(timeline, first.from);
    let mut pipeline = Pipeline::open(first.media, start, keys, domain, Arc::clone(stop))?;
    add_others(&mut pipeline, &known, domain, &mut makings[1..]);
    let mut cutting: Vec<Cutting> = (makings.iter())
        .map(|making| Cutting::from(making.from))
        .collect();
    // Where each version's `segment` ends is known: its first's above,
    // each after it as it's cut.
    let read = read_through(&mut pipeline, stop, Broken::Fails, &mut |pipeline, out| {
        let version = out.version;
        if !pipeline.making(version) {
            return Ok(true);
        }
        let making = &mut makings[version];
        if making.stop.load(Ordering::Relaxed) {
            pipeline.end(version);
            return Ok(pipeline.makes());
        }
        let cutting = &mut cutting[version];
        let leader = out.output == 0;
        let time = out.time;
        // At a keyframe, or the frame a segment is cut at between them.
        let cuts = out.key || known.timeline.forced(cutting.segment + 1);
        let held = !leader && past(&known.timeline, cutting.segment, &out, false);
        let mut out = Some(out);
        if held {
            // It starts after this segment, and waits for the leading
            // stream's keyframe to cut it.
            cutting.held.extend(out.take());
        }
        loop {
            let next = cutting.segment + 1;
            let due = match &out {
                Some(out) => leader && cuts && past(&known.timeline, cutting.segment, out, true),
                // The picture stands still, or ended.
                None => {
                    let longest = making.media.segment * LONGEST_COPIED;
                    let last = pipeline.last_frame(version);
                    next < known.timeline.len()
                        && time >= known.timeline.start(next) + longest
                        && !last
                            .is_some_and(|out| past(&known.timeline, cutting.segment, out, true))
                }
            };
            if !due {
                break;
            }
            if held && let Some(frame) = pipeline.let_go_of_frame(version) {
                cutting.write(pipeline, frame)?;
            }
            // A gap in the media leaves segments with nothing in them.
            match cutting.end((pipeline, version), &mut known, stop, making)? {
                Ended::Next => {}
                Ended::Version => return Ok(pipeline.makes()),
                Ended::Job => return Ok(false),
            }
        }
        if let Some(out) = out {
            cutting.write(pipeline, out)?;
        }
        Ok(true)
    })?;
    if !read {
        return Ok(());
    }
    if !finish(&mut pipeline, makings, &mut cutting, (&mut known, stop))? {
        return Ok(());
    }
    if !pipeline.makes() || !known.all(stop) {
        return Ok(());
    }
    // The media ended before the segments the timeline has after this.
    for (version, making) in makings.iter_mut().enumerate() {
        if !pipeline.making(version) {
            continue;
        }
        for rest in cutting[version].segment + 1..known.timeline.len() {
            if !(making.deliver)(Product::Segment(rest, Vec::new())) {
                break;
            }
        }
    }
    Ok(())
}

/// Add the versions of `makings` after the first to `pipeline`, each from
/// where it says, if where that is is known: one that can't be made with
/// the first is told so.
fn add_others(
    pipeline: &mut Pipeline,
    known: &Known<'_>,
    domain: Domain,
    makings: &mut [Making<'_>],
) {
    for making in makings {
        let from = making.from;
        // Not waited for, as the first is made meanwhile.
        let added = if known.reached(from) {
            let (start, keys) = (
                start_of(&known.timeline, from),
                keys_from(&known.timeline, from),
            );
            pipeline.add(making.media, start, keys, domain).map(drop)
        } else {
            pipeline.skip();
            Err(Error::Mux(format!(
                "where segment {from} ends isn't known yet"
            )))
        };
        if let Err(err) = added {
            (making.deliver)(Product::Failed(err));
        }
    }
}

/// End the segment each version still made is cut to, with the media, and
/// those after it that sound is held for, and hand them over. False if the
/// job is stopped first.
fn finish(
    pipeline: &mut Pipeline,
    makings: &mut [Making<'_>],
    cutting: &mut [Cutting],
    (known, stop): (&mut Known<'_>, &AtomicBool),
) -> Result<bool, Error> {
    for (version, making) in makings.iter_mut().enumerate() {
        if !pipeline.making(version) {
            continue;
        }
        let cutting = &mut cutting[version];
        while !cutting.held.is_empty() {
            match cutting.end((pipeline, version), known, stop, making)? {
                Ended::Next => {}
                Ended::Version => break,
                Ended::Job => return Ok(false),
            }
        }
        if !pipeline.making(version) {
            continue;
        }
        let last = Product::Segment(cutting.segment, pipeline.muxer(version)?.finish()?);
        if !hand_over(
            pipeline.muxer(version)?,
            last,
            Product::Init,
            making.deliver,
        ) {
            pipeline.end(version);
        }
    }
    Ok(true)
}

/// What makes the versions of a file a job makes: `make_versions`.
type MakeVersions = fn(&Cuts, &Arc<AtomicBool>, &mut [Making<'_>]) -> Result<(), Error>;

/// What a job makes of one version, as the code that makes it sees it,
/// which looks at it all the time, under no lock: the version's state says
/// how far, and lets go of it (`Vod::let_go`).
#[derive(Default)]
struct Branch {
    /// Its version no longer wants it, or it's ended.
    stop: AtomicBool,
}

impl Branch {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// A job, and what it makes of each version.
struct Job {
    /// Set once it makes no version, which stops it.
    stop: Arc<AtomicBool>,
    branches: Mutex<Vec<Arc<Branch>>>,
}

impl Job {
    fn new(branch: &Arc<Branch>) -> Arc<Self> {
        Arc::new(Self {
            stop: Arc::default(),
            branches: Mutex::new(vec![Arc::clone(branch)]),
        })
    }

    /// Stop making `branch`; and the job, once it makes no other, waking
    /// it where it waits for `cuts`' scan.
    fn let_go(&self, branch: &Branch, cuts: &Cuts) {
        branch.stop.store(true, Ordering::Relaxed);
        if lock(&self.branches).iter().all(|branch| branch.stopped()) {
            cuts.stop(&self.stop);
        }
    }
}

/// A version a job of another makes, where the device moved from it.
struct Rider {
    vod: Arc<Vod>,
    id: u64,
    from: usize,
    branch: Arc<Branch>,
}

/// A file's HLS segments, made as they are asked for.
pub(crate) struct Vod {
    media: Arc<Media>,
    cuts: Arc<Cuts>,
    make: MakeVersions,
    /// The cast's other versions, which a job of this one makes too where
    /// the device moved from them.
    others: OnceLock<Vec<Weak<Vod>>>,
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
    /// The job that makes it, if one does: what else is said of one that's
    /// let go of, or comes to its end, is said by `Vod::let_go`.
    job: Option<Running>,
    /// The last segment asked for.
    wanted: usize,
    /// Jobs started so far, each one's id.
    jobs: u64,
    /// The last job that failed, and why.
    failure: Option<(u64, String)>,
    stage: Stage,
    /// How many requests wait for a segment or the init segment.
    asking: usize,
    /// Where the device moved from it to another version, and the segment
    /// it's made till for it, by the next job of another version.
    overlap: Option<(usize, usize)>,
    /// How many times a request has waited, for the tests to see.
    #[cfg(test)]
    waits: usize,
}

/// Whether a version is made as it's asked for.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Stage {
    #[default]
    Open,
    /// The device plays another version: its job is kept till no request
    /// waits on it.
    Resting,
    /// For good: nothing more is made.
    Closed,
}

struct Running {
    id: u64,
    /// Where it started, for the tests to see.
    #[cfg(test)]
    from: usize,
    next: usize,
    /// The segment it ends before, where it's made past where the device
    /// moved from this version to another; none, where the device plays
    /// it, which the job is kept a few segments ahead of.
    until: Option<usize>,
    branch: Arc<Branch>,
    job: Arc<Job>,
}

impl VodState {
    /// It rests no more, where it did: whether so.
    fn wake(&mut self) -> bool {
        let rested = self.stage == Stage::Resting;
        if rested {
            self.stage = Stage::Open;
        }
        rested
    }
}

impl Running {
    /// Whether it makes `segment` next or a little after.
    fn makes(&self, segment: usize) -> bool {
        self.next <= segment && segment <= self.next + REACH
    }

    /// End it before segment `until`, if it ends later.
    fn end_before(&mut self, until: usize) {
        self.until = Some(self.until.map_or(until, |now| now.min(until)));
    }
}

impl VodState {
    /// Job `id`, while it makes this version.
    fn running(&mut self, id: u64) -> Option<&mut Running> {
        self.job.as_mut().filter(|job| job.id == id)
    }
}

impl Vod {
    /// Creates the segments of one version of the video.
    ///
    /// The first job starts with the first request.
    pub fn new(media: Arc<Media>, cuts: Arc<Cuts>) -> Arc<Self> {
        Self::made_by(media, cuts, make_versions)
    }

    /// Creates the segments of all versions of the video of a cast.
    ///
    /// One job can make more than one version when the device changes between
    /// them. All versions use the same `cuts`.
    pub fn versions(
        media: impl IntoIterator<Item = Arc<Media>>,
        cuts: &Arc<Cuts>,
    ) -> Vec<Arc<Self>> {
        let versions: Vec<Arc<Self>> = (media.into_iter())
            .map(|media| Self::new(media, Arc::clone(cuts)))
            .collect();
        Self::group(&versions);
        versions
    }

    /// Have each of `versions`, a cast's, made with the others where the
    /// device moves between them.
    fn group(versions: &[Arc<Self>]) {
        for (number, vod) in versions.iter().enumerate() {
            let others = (versions.iter().enumerate())
                .filter(|(other, _)| *other != number)
                .map(|(_, other)| Arc::downgrade(other))
                .collect();
            vod.others.set(others).ok();
        }
    }

    fn made_by(media: Arc<Media>, cuts: Arc<Cuts>, make: MakeVersions) -> Arc<Self> {
        Self::made_within(media, cuts, make, BUDGET)
    }

    /// Made by `make`, keeping `budget` bytes of segments as `BUDGET` says.
    fn made_within(
        media: Arc<Media>,
        cuts: Arc<Cuts>,
        make: MakeVersions,
        budget: usize,
    ) -> Arc<Self> {
        Self::timed_within(media, cuts, make, budget, Clock::system())
    }

    /// As `made_within`, its requests timed by `clock`.
    fn timed_within(
        media: Arc<Media>,
        cuts: Arc<Cuts>,
        make: MakeVersions,
        budget: usize,
        clock: Clock,
    ) -> Arc<Self> {
        Arc::new(Self {
            media,
            cuts,
            make,
            others: OnceLock::new(),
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

    /// Returns the start times of the segments.
    pub fn cuts(&self) -> &Cuts {
        &self.cuts
    }

    /// Returns the media playlist, and whether it is complete.
    ///
    /// A complete playlist lists all segments, and does not change again.
    pub fn playlist(&self) -> (Arc<Vec<u8>>, bool) {
        let kind = self.media.kind;
        self.listing(&self.playlist, |timeline, extent| {
            playlist::vod(timeline, extent, kind)
        })
    }

    /// Returns the playlist of the subtitles, and whether it is complete.
    ///
    /// It lists one WebVTT file for each segment.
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

    /// Returns the init segment, and waits until it exists.
    ///
    /// The init segment is the header of fragmented MP4, which a device needs
    /// before the first segment.
    ///
    /// # Errors
    ///
    /// Returns an error if the job fails, if the cast ended, or if the wait
    /// takes longer than 60 seconds.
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
            if state.stage == Stage::Closed {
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

    /// Returns the init segment if it exists, without a wait and without a new
    /// job.
    pub fn made_init(&self) -> Option<Arc<Vec<u8>>> {
        lock(&self.state).init.clone()
    }

    /// Returns `true` if a job makes segments of this version now.
    pub fn running(&self) -> bool {
        lock(&self.state).job.is_some()
    }

    /// Returns a segment if it exists, without a wait and without a new job.
    pub fn made(&self, segment: usize) -> Option<Arc<Vec<u8>>> {
        lock(&self.state).segments.get(&segment).cloned()
    }

    /// Returns a segment, and waits until it exists.
    ///
    /// If no job makes this segment soon, a new job starts there.
    ///
    /// # Errors
    ///
    /// Returns an error in these cases:
    ///
    /// - The job fails.
    /// - The cast ended.
    /// - Another request asked for a segment far away.
    /// - The wait takes longer than 60 seconds.
    pub fn segment(self: &Arc<Self>, segment: usize) -> Result<Arc<Vec<u8>>, Error> {
        self.asked(|| self.wait_for(segment))
    }

    /// What `ask` answers, a request waiting on this version as it does:
    /// a device asking for it plays it, its job kept ahead of it, however
    /// far it was to make it. Once none waits, a version the device moved
    /// from while one did has its job stopped.
    fn asked<T>(&self, ask: impl FnOnce() -> T) -> T {
        {
            let mut state = lock(&self.state);
            state.asking += 1;
            Self::play(&mut state);
        }
        let answer = ask();
        let mut state = lock(&self.state);
        state.asking -= 1;
        if state.asking == 0 && state.wake() {
            self.let_go(&mut state);
        }
        answer
    }

    /// The device plays this version: its job is kept ahead of it.
    fn play(state: &mut VodState) {
        state.wake();
        state.overlap = None;
        if let Some(job) = &mut state.job {
            job.until = None;
        }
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
            if state.stage == Stage::Closed {
                return Err(Error::Source("the cast has ended".into()));
            }
            // Not one the job made already, which isn't kept or it'd be
            // had: the job doesn't make it again.
            let coming = state.job.as_ref().is_some_and(|job| job.makes(segment));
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

    /// Returns the segment that the device asked for last.
    pub fn wanted(&self) -> usize {
        lock(&self.state).wanted
    }

    /// Sets the segment at which the first job starts.
    ///
    /// This has no effect if a job started before. Use it for a version that
    /// the device changes to.
    pub fn start_near(&self, segment: usize) {
        let mut state = lock(&self.state);
        if state.jobs == 0 {
            state.wanted = segment;
        }
    }

    /// Tells two versions that the device changes from `left` to `played`, at
    /// a segment.
    ///
    /// The version `left` continues for some segments after the change, so
    /// that the device can go back.
    pub fn moved(left: &Self, played: &Self, segment: usize) {
        let carried = played.moved_to(segment);
        left.moved_from(segment, carried);
    }

    /// The device moves to this version, which it plays from `segment`.
    /// True where that's made, or its job makes it next or a little after:
    /// asking for it starts no job, and the job is kept ahead of the device
    /// from now on.
    fn moved_to(&self, segment: usize) -> bool {
        let mut state = lock(&self.state);
        let carried = state.segments.contains_key(&segment)
            || state.job.as_ref().is_some_and(|job| job.makes(segment));
        if carried {
            state.wanted = segment;
            Self::play(&mut state);
            self.changed.notify_all();
        }
        carried
    }

    /// Stops the job of a version that the device does not play.
    ///
    /// If a request waits for a segment, the job continues until the request
    /// has its answer. A new request starts a new job.
    pub fn rest(&self) {
        let mut state = lock(&self.state);
        state.overlap = None;
        if state.asking > 0 && state.stage != Stage::Closed {
            state.stage = Stage::Resting;
        } else {
            self.let_go(&mut state);
        }
    }

    /// The device moved from this version to another, which it plays from
    /// `segment`: this one is made till `OVERLAP` segments past it, should
    /// it come back. Its job makes them, where it goes on, as `keep` says
    /// the other's does, or a request waits on it; else the next job of
    /// the other does, from the same decode, and its own stops.
    fn moved_from(&self, segment: usize, keep: bool) {
        let mut state = lock(&self.state);
        let until = segment + OVERLAP;
        let asked = state.asking > 0;
        match &mut state.job {
            Some(job) if keep || asked => {
                job.end_before(until);
                state.wake();
                self.changed.notify_all();
            }
            _ => {
                self.let_go(&mut state);
                state.overlap = Some((segment, until));
            }
        }
    }

    /// The job that makes this version, if one does, makes it no more, as
    /// it failed, isn't wanted or came to its end: said here alone, to all
    /// who go by it at once.
    fn let_go(&self, state: &mut VodState) {
        if let Some(job) = state.job.take() {
            job.job.let_go(&job.branch, &self.cuts);
            self.changed.notify_all();
        }
    }

    /// Have `job`, which makes another version from segment `from`, make
    /// this one too, where the device moved from it to that one: from the
    /// first segment past where it moved, and from `from`, that isn't
    /// made, till its overlap ends. Its job, should it have one, makes
    /// it; else, none does once the overlap's over.
    fn board(self: &Arc<Self>, from: usize, job: &Arc<Job>) -> Option<Rider> {
        let mut state = lock(&self.state);
        let (moved, until) = state.overlap.take()?;
        if state.stage == Stage::Closed || state.job.is_some() {
            return None;
        }
        // Not where it moved, which the version moved to has first.
        let mut first = from.max(moved + 1);
        while first < until && state.segments.contains_key(&first) {
            first += 1;
        }
        if first >= until {
            return None;
        }
        state.jobs += 1;
        let id = state.jobs;
        let branch = Arc::<Branch>::default();
        lock(&job.branches).push(Arc::clone(&branch));
        state.job = Some(Running {
            id,
            #[cfg(test)]
            from: first,
            next: first,
            until: Some(until),
            branch: Arc::clone(&branch),
            job: Arc::clone(job),
        });
        self.changed.notify_all();
        log::debug!(
            "segments {first} to {until} of a version the device moved from are made with the one it plays"
        );
        Some(Rider {
            vod: Arc::clone(self),
            id,
            from: first,
            branch,
        })
    }

    /// Stops the job, and removes all segments.
    ///
    /// No new job can start after this.
    pub fn close(&self) {
        self.cuts.close();
        let mut state = lock(&self.state);
        state.stage = Stage::Closed;
        self.let_go(&mut state);
        state.segments.clear();
        self.changed.notify_all();
    }

    /// How many times a request has waited.
    #[cfg(test)]
    pub(crate) fn waits(&self) -> usize {
        lock(&self.state).waits
    }

    /// Whether a job makes any of its segments from `segment` on.
    #[cfg(test)]
    pub(crate) fn makes_past(&self, segment: usize) -> bool {
        let state = lock(&self.state);
        (state.job.as_ref()).is_some_and(|job| job.until.is_none_or(|until| until > segment))
    }

    /// Once no job makes its segments.
    #[cfg(test)]
    pub(crate) fn idle(&self) {
        let mut state = lock(&self.state);
        while state.job.is_some() {
            state = sync::wait(&self.changed, state);
        }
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

    /// Start a job making segments from `from`, stopping the one before;
    /// with it, the versions the device moved from.
    fn start(self: &Arc<Self>, state: &mut VodState, from: usize) -> u64 {
        self.let_go(state);
        state.overlap = None;
        state.jobs += 1;
        let id = state.jobs;
        let branch = Arc::<Branch>::default();
        let job = Job::new(&branch);
        state.job = Some(Running {
            id,
            #[cfg(test)]
            from,
            next: from,
            until: None,
            branch: Arc::clone(&branch),
            job: Arc::clone(&job),
        });
        let vod = Arc::clone(self);
        let spawned = thread::Builder::new()
            .name("stream-server segments".into())
            .spawn(move || vod.run(id, from, &branch, &job));
        if let Err(err) = spawned {
            self.let_go(state);
            state.failure = Some((id, format!("can't start making segments: {err}")));
        }
        self.changed.notify_all();
        id
    }

    /// Make segments from `from` with job `id`, and those of the versions
    /// the device moved from that board it.
    fn run(self: &Arc<Self>, id: u64, from: usize, branch: &Arc<Branch>, job: &Arc<Job>) {
        let others = self.others.get().into_iter().flatten();
        let riders: Vec<Rider> = (others.filter_map(Weak::upgrade))
            .filter_map(|other| other.board(from, job))
            .collect();
        let result = sync::unwound("making segments", || {
            let mut first = |product: Product| self.store(id, product);
            let mut delivers: Vec<_> = (riders.iter())
                .map(|rider| move |product: Product| rider.vod.store(rider.id, product))
                .collect();
            let mut makings = vec![Making {
                media: &self.media,
                from,
                stop: &branch.stop,
                deliver: &mut first,
            }];
            for (rider, deliver) in riders.iter().zip(&mut delivers) {
                makings.push(Making {
                    media: &rider.vod.media,
                    from: rider.from,
                    stop: &rider.branch.stop,
                    deliver,
                });
            }
            (self.make)(&self.cuts, &job.stop, &mut makings)
        });
        let failed = result.err().map(|err| err.to_string());
        self.ended(id, from, failed.clone());
        for rider in &riders {
            (rider.vod).ended(rider.id, rider.from, failed.clone());
        }
    }

    /// Job `id`, which made segments from `from`, is over; where it
    /// failed, why, unless it was let go of before.
    fn ended(&self, id: u64, from: usize, failed: Option<String>) {
        let mut state = lock(&self.state);
        if state.running(id).is_none() {
            return;
        }
        if let Some(why) = failed {
            log::warn!("making segments from {from} failed: {why}");
            state.failure = Some((id, why));
        }
        self.let_go(&mut state);
    }

    /// Keep what job `id` made of this version; then, with a segment, wait
    /// while the job is far enough ahead, where the device plays it, or let
    /// go of the job at its last. False when the job is to make no more of
    /// it.
    fn store(&self, id: u64, product: Product) -> bool {
        let mut state = lock(&self.state);
        let Some(job) = state.running(id) else {
            return false;
        };
        match product {
            Product::Init(bytes) => {
                state.init.get_or_insert_with(|| Arc::new(bytes));
            }
            Product::Failed(err) => {
                log::debug!("a version isn't made with the one the device plays: {err}");
                state.failure = Some((id, err.to_string()));
                self.let_go(&mut state);
            }
            Product::Segment(segment, bytes) => {
                job.next = segment + 1;
                let until = job.until;
                state.segments.insert(segment, Arc::new(bytes));
                let low = state.wanted.saturating_sub(BEHIND);
                let ahead = state.wanted + AHEAD + REACH + 1;
                let high = until.map_or(ahead, |until| ahead.max(until - 1));
                state
                    .segments
                    .retain(|kept, _| (low..=high).contains(kept) || *kept == segment);
                self.within_budget(&mut state, segment);
                self.changed.notify_all();
                while let Some(until) = state.running(id).map(|job| job.until) {
                    match until {
                        Some(until) if segment + 1 >= until => self.let_go(&mut state),
                        Some(_) => break,
                        None if segment < state.wanted + AHEAD => break,
                        None => {
                            let _rests = self.cuts.resting();
                            state = sync::wait(&self.changed, state);
                        }
                    }
                }
            }
        }
        self.changed.notify_all();
        state.running(id).is_some()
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
#[path = "tests/vod_samples.rs"]
mod samples;

#[cfg(test)]
#[path = "tests/vod_hardware.rs"]
mod hardware;

#[cfg(test)]
#[path = "bench/vod.rs"]
mod bench;
