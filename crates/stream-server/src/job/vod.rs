//! The HLS segments of a file.
//!
//! A job makes the segments, and works a little ahead of the device. A cast
//! can have more than one version of the video, with different bit rates.
//! After the device changes to another version, one job makes both versions
//! for some segments. The device can then go back without a delay.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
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

/// The HLS segments of one version of a file's video, made as they are
/// asked for.
///
/// A clone is of the same version. The versions of a cast share one lock, as
/// a job makes more than one of them, and the device moves between them.
#[derive(Clone)]
pub(crate) struct Vod {
    number: usize,
    cast: Arc<Versions>,
}

/// The versions of a cast's video.
struct Versions {
    versions: Vec<Version>,
    cuts: Arc<Cuts>,
    make: MakeVersions,
    /// `BUDGET`, but in tests.
    budget: usize,
    states: Mutex<States>,
    changed: Condvar,
    /// What a request's `WAIT` is timed by.
    clock: Clock,
    /// Rung as a request waits, for the tests to see.
    #[cfg(test)]
    waiting: Condvar,
}

/// What a version is made of, and what's made of it once.
struct Version {
    media: Arc<Media>,
    /// The media playlist and the subtitles', made once they list every
    /// segment.
    playlist: OnceLock<Arc<Vec<u8>>>,
    subtitles: OnceLock<Arc<Vec<u8>>>,
}

/// How far each version is made, by its number, and which the device plays.
struct States {
    versions: Vec<VodState>,
    /// None till it asked for a segment.
    playing: Option<Playing>,
}

/// The version of its video a device plays.
#[derive(Clone, Copy)]
struct Playing {
    /// The one it last asked for a segment of.
    version: usize,
    /// The one it played before, made on a little past where it moved from
    /// it.
    left: Option<usize>,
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

/// What a job makes of a version.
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
    /// Tells the code that makes this version that it's let go of. That
    /// looks at it all the time, under no lock.
    stop: Arc<AtomicBool>,
    /// Stops the whole job, once it makes no version: one for all it makes,
    /// which tells it from another job.
    stop_job: Arc<AtomicBool>,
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

    /// The device plays this version: its job is kept ahead of it.
    fn play(&mut self) {
        self.wake();
        self.overlap = None;
        if let Some(job) = &mut self.job {
            job.until = None;
        }
    }

    /// Job `id`, while it makes this version.
    fn running(&mut self, id: u64) -> Option<&mut Running> {
        self.job.as_mut().filter(|job| job.id == id)
    }

    /// Why the job a request started failed, if it did.
    fn failed(&self, mine: Option<u64>) -> Option<Error> {
        match (&self.failure, mine) {
            (Some((id, why)), Some(mine)) if *id == mine => Some(Error::Source(why.clone())),
            _ => None,
        }
    }

    /// The segment till which a job from segment `from` of the version the
    /// device moved to makes this one too, and the first it makes: past
    /// where the device moved, which the version moved to has first, and
    /// not made yet. None where it makes none.
    fn boards(&mut self, from: usize) -> Option<(usize, usize)> {
        let (moved, until) = self.overlap.take()?;
        if self.stage == Stage::Closed || self.job.is_some() {
            return None;
        }
        let mut first = from.max(moved + 1);
        while first < until && self.segments.contains_key(&first) {
            first += 1;
        }
        (first < until).then_some((first, until))
    }

    /// Let go of the segments behind the one asked for, oldest first, while
    /// those kept come to more than `budget`: but the one just behind, and
    /// `made`, which a request may be waiting for.
    fn keep_within(&mut self, budget: usize, made: usize) {
        let mut kept: usize = self.segments.values().map(|bytes| bytes.len()).sum();
        let behind: Vec<usize> = (self.segments)
            .range(..self.wanted.saturating_sub(1))
            .map(|(&segment, _)| segment)
            .filter(|&segment| segment != made)
            .collect();
        for segment in behind {
            if kept <= budget {
                break;
            }
            kept -= (self.segments.remove(&segment)).map_or(0, |bytes| bytes.len());
        }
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

/// A version a job makes, as the job's thread knows it.
struct Part {
    vod: Vod,
    id: u64,
    from: usize,
    stop: Arc<AtomicBool>,
}

impl Vod {
    /// Creates the segments of all versions of the video of a cast.
    ///
    /// The first job starts with the first request. One job can make more
    /// than one version when the device changes between them. All versions
    /// use the same `cuts`.
    pub fn versions(media: impl IntoIterator<Item = Arc<Media>>, cuts: &Arc<Cuts>) -> Vec<Self> {
        Self::versions_by(media, cuts, make_versions, (BUDGET, Clock::system()))
    }

    /// Versions made by `make`, keeping `budget` bytes of segments each as
    /// `BUDGET` says, their requests timed by `clock`.
    fn versions_by(
        media: impl IntoIterator<Item = Arc<Media>>,
        cuts: &Arc<Cuts>,
        make: MakeVersions,
        (budget, clock): (usize, Clock),
    ) -> Vec<Self> {
        let versions: Vec<_> = (media.into_iter())
            .map(|media| Version {
                media,
                playlist: OnceLock::new(),
                subtitles: OnceLock::new(),
            })
            .collect();
        let states = States {
            versions: versions.iter().map(|_| VodState::default()).collect(),
            playing: None,
        };
        let cast = Arc::new(Versions {
            versions,
            cuts: Arc::clone(cuts),
            make,
            budget,
            states: Mutex::new(states),
            changed: Condvar::new(),
            clock,
            #[cfg(test)]
            waiting: Condvar::new(),
        });
        (0..cast.versions.len())
            .map(|number| Self {
                number,
                cast: Arc::clone(&cast),
            })
            .collect()
    }

    /// The cast's version `number`.
    fn version(&self, number: usize) -> Self {
        Self {
            number,
            cast: Arc::clone(&self.cast),
        }
    }

    fn media(&self) -> &Media {
        &self.cast.versions[self.number].media
    }

    fn lock(&self) -> MutexGuard<'_, States> {
        lock(&self.cast.states)
    }

    /// Returns the start times of the segments.
    pub fn cuts(&self) -> &Cuts {
        &self.cast.cuts
    }

    /// Returns the media playlist, and whether it is complete.
    ///
    /// A complete playlist lists all segments, and does not change again.
    pub fn playlist(&self) -> (Arc<Vec<u8>>, bool) {
        let kind = self.media().kind;
        let last = &self.cast.versions[self.number].playlist;
        self.listing(last, |timeline, extent| {
            playlist::vod(timeline, extent, kind)
        })
    }

    /// Returns the playlist of the subtitles, and whether it is complete.
    ///
    /// It lists one WebVTT file for each segment.
    pub fn subtitles_playlist(&self) -> (Arc<Vec<u8>>, bool) {
        let last = &self.cast.versions[self.number].subtitles;
        self.listing(last, playlist::subtitles)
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
        self.cuts().read(|timeline, extent| {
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
    /// before the first segment. If the device plays another version, it
    /// changes to this one, so the first job starts at the segment that it
    /// asked for last there.
    ///
    /// # Errors
    ///
    /// Returns an error if the job fails, if the cast ended, or if the wait
    /// takes longer than 60 seconds.
    pub fn init(&self) -> Result<Arc<Vec<u8>>, Error> {
        self.start_where_played();
        self.asked(|| self.wait_for_init())
    }

    /// As the device plays another version, it moves from that to this one,
    /// whose first job starts where it plays.
    fn start_where_played(&self) {
        let mut states = self.lock();
        let Some(Playing { version, .. }) = states.playing else {
            return;
        };
        if version == self.number {
            return;
        }
        let segment = states.versions[version].wanted;
        let mine = &mut states.versions[self.number];
        if mine.jobs == 0 {
            mine.wanted = segment;
        }
        self.version(version).left_for(self, &mut states, segment);
    }

    fn wait_for_init(&self) -> Result<Arc<Vec<u8>>, Error> {
        let deadline = self.cast.clock.now() + WAIT;
        let mut states = self.lock();
        let mut mine = None;
        loop {
            let state = &states.versions[self.number];
            if let Some(init) = &state.init {
                return Ok(Arc::clone(init));
            }
            if state.stage == Stage::Closed {
                return Err(Error::Source("the cast has ended".into()));
            }
            if state.job.is_none() {
                if let Some(err) = state.failed(mine) {
                    return Err(err);
                }
                if mine.is_some() {
                    return Err(Error::Mux("the init segment wasn't made".into()));
                }
                let from = state.wanted;
                mine = Some(self.start(&mut states, from));
            }
            states = self.wait(states, deadline)?;
        }
    }

    /// Returns the init segment if it exists, without a wait and without a new
    /// job.
    pub fn made_init(&self) -> Option<Arc<Vec<u8>>> {
        self.lock().versions[self.number].init.clone()
    }

    /// Returns `true` if a job makes segments of this version now.
    pub fn running(&self) -> bool {
        self.lock().versions[self.number].job.is_some()
    }

    /// Returns a segment if it exists, without a wait and without a new job.
    pub fn made(&self, segment: usize) -> Option<Arc<Vec<u8>>> {
        let states = self.lock();
        states.versions[self.number].segments.get(&segment).cloned()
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
    pub fn segment(&self, segment: usize) -> Result<Arc<Vec<u8>>, Error> {
        self.asked(|| self.wait_for(segment))
    }

    /// What `ask` answers, a request waiting on this version as it does:
    /// a device asking for it plays it, its job kept ahead of it, however
    /// far it was to make it. Once none waits, a version the device moved
    /// from while one did has its job stopped.
    fn asked<T>(&self, ask: impl FnOnce() -> T) -> T {
        {
            let state = &mut self.lock().versions[self.number];
            state.asking += 1;
            state.play();
        }
        let answer = ask();
        let mut states = self.lock();
        let state = &mut states.versions[self.number];
        state.asking -= 1;
        if state.asking == 0 && state.wake() {
            self.let_go(&mut states);
        }
        answer
    }

    fn wait_for(&self, segment: usize) -> Result<Arc<Vec<u8>>, Error> {
        let deadline = self.cast.clock.now() + WAIT;
        let mut states = self.lock();
        states.versions[self.number].wanted = segment;
        self.cast.changed.notify_all();
        let mut mine = None;
        let mut started = 0;
        loop {
            let state = &states.versions[self.number];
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
                if let Some(err) = state.failed(mine) {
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
                mine = Some(self.start(&mut states, segment));
                started += 1;
            }
            states = self.wait(states, deadline)?;
        }
    }

    /// Tells the versions of the cast that the device plays this one, because
    /// it asks for a segment of it. Returns `true` if it played no version or
    /// another one before.
    ///
    /// The version that it played before continues for some segments after the
    /// change, so that the device can go back. The jobs of all other versions
    /// stop. If a request waits for a segment of such a version, its job
    /// continues until the request has its answer.
    pub fn plays(&self, segment: usize) -> bool {
        let mut states = self.lock();
        let before = states.playing.map(|playing| playing.version);
        let changed = before != Some(self.number);
        let left = if changed {
            before
        } else {
            states.playing.and_then(|playing| playing.left)
        };
        states.playing = Some(Playing {
            version: self.number,
            left,
        });
        for other in (0..self.cast.versions.len()).filter(|other| *other != self.number) {
            let other = self.version(other);
            if before == Some(other.number) {
                other.left_for(self, &mut states, segment);
            } else if left != Some(other.number) {
                other.rest(&mut states);
            }
        }
        changed
    }

    /// The device moves from this version to `played`, which it plays from
    /// `segment`: this one is made on past that, should it come back.
    fn left_for(&self, played: &Self, states: &mut States, segment: usize) {
        let carried = played.moved_to(states, segment);
        self.moved_from(states, segment, carried);
    }

    /// The device moves to this version, which it plays from `segment`.
    /// True where that's made, or its job makes it next or a little after:
    /// asking for it starts no job, and the job is kept ahead of the device
    /// from now on.
    fn moved_to(&self, states: &mut States, segment: usize) -> bool {
        let state = &mut states.versions[self.number];
        let carried = state.segments.contains_key(&segment)
            || state.job.as_ref().is_some_and(|job| job.makes(segment));
        if carried {
            state.wanted = segment;
            state.play();
            self.cast.changed.notify_all();
        }
        carried
    }

    /// Stop the job of this version, which the device doesn't play: once no
    /// request waits on it, where one does. A new request starts a new job.
    fn rest(&self, states: &mut States) {
        let state = &mut states.versions[self.number];
        state.overlap = None;
        if state.asking > 0 && state.stage != Stage::Closed {
            state.stage = Stage::Resting;
        } else {
            self.let_go(states);
        }
    }

    /// The device moved from this version to another, which it plays from
    /// `segment`: this one is made till `OVERLAP` segments past it, should
    /// it come back. Its job makes them, where it goes on, as `keep` says
    /// the other's does, or a request waits on it; else the next job of
    /// the other does, from the same decode, and its own stops.
    fn moved_from(&self, states: &mut States, segment: usize, keep: bool) {
        let state = &mut states.versions[self.number];
        let until = segment + OVERLAP;
        let asked = state.asking > 0;
        match &mut state.job {
            Some(job) if keep || asked => {
                job.end_before(until);
                state.wake();
                self.cast.changed.notify_all();
            }
            _ => {
                self.let_go(states);
                states.versions[self.number].overlap = Some((segment, until));
            }
        }
    }

    /// The job that makes this version, if one does, makes it no more, as
    /// it failed, isn't wanted or came to its end: said here alone, to all
    /// who go by it at once. The job stops once it makes no other, woken
    /// where it waits for the cuts' scan.
    fn let_go(&self, states: &mut States) {
        let Some(gone) = states.versions[self.number].job.take() else {
            return;
        };
        gone.stop.store(true, Ordering::Relaxed);
        let mut running = states
            .versions
            .iter()
            .filter_map(|state| state.job.as_ref());
        if !running.any(|other| Arc::ptr_eq(&other.stop_job, &gone.stop_job)) {
            self.cuts().stop(&gone.stop_job);
        }
        self.cast.changed.notify_all();
    }

    /// Stops the job, and removes all segments.
    ///
    /// No new job can start after this.
    pub fn close(&self) {
        self.cuts().close();
        let mut states = self.lock();
        self.let_go(&mut states);
        let state = &mut states.versions[self.number];
        state.stage = Stage::Closed;
        state.segments.clear();
        self.cast.changed.notify_all();
    }

    #[cfg_attr(not(test), expect(unused_mut))]
    fn wait<'a>(
        &self,
        mut states: MutexGuard<'a, States>,
        deadline: Instant,
    ) -> Result<MutexGuard<'a, States>, Error> {
        #[cfg(test)]
        {
            states.versions[self.number].waits += 1;
            self.cast.waiting.notify_all();
        }
        wait_until(
            &self.cast.changed,
            states,
            (deadline, &self.cast.clock),
            "making the segment took too long",
        )
    }

    /// Start a job making segments from `from`, stopping the one before;
    /// with it, the versions the device moved from.
    fn start(&self, states: &mut States, from: usize) -> u64 {
        self.let_go(states);
        states.versions[self.number].overlap = None;
        let stop_job = Arc::<AtomicBool>::default();
        let first = self.begin(states, (from, None), &stop_job);
        let id = first.id;
        let mut parts = vec![first];
        for other in (0..self.cast.versions.len()).filter(|other| *other != self.number) {
            if let Some((first, until)) = states.versions[other].boards(from) {
                log::debug!(
                    "segments {first} to {until} of a version the device moved from are made with the one it plays"
                );
                parts.push((self.version(other)).begin(states, (first, Some(until)), &stop_job));
            }
        }
        let (cast, made) = (Arc::clone(&self.cast), Arc::new(parts));
        let spawned = thread::Builder::new()
            .name("stream-server segments".into())
            .spawn({
                let made = Arc::clone(&made);
                move || cast.run(&made, &stop_job)
            });
        if let Err(err) = spawned {
            for part in &*made {
                let why = format!("can't start making segments: {err}");
                part.vod.end(states, part.id, Some(why));
            }
        }
        self.cast.changed.notify_all();
        id
    }

    /// The job that `stop_job` stops makes this version from segment `from`
    /// on, till `until`, if it's given.
    fn begin(
        &self,
        states: &mut States,
        (from, until): (usize, Option<usize>),
        stop_job: &Arc<AtomicBool>,
    ) -> Part {
        let state = &mut states.versions[self.number];
        state.jobs += 1;
        let id = state.jobs;
        let stop = Arc::<AtomicBool>::default();
        state.job = Some(Running {
            id,
            #[cfg(test)]
            from,
            next: from,
            until,
            stop: Arc::clone(&stop),
            stop_job: Arc::clone(stop_job),
        });
        Part {
            vod: self.clone(),
            id,
            from,
            stop,
        }
    }

    /// Job `id`, which makes this version, is over; where it failed, why,
    /// unless it was let go of before.
    fn end(&self, states: &mut States, id: u64, failed: Option<String>) {
        let state = &mut states.versions[self.number];
        if state.running(id).is_none() {
            return;
        }
        if let Some(why) = failed {
            state.failure = Some((id, why));
        }
        self.let_go(states);
    }

    /// Keep what job `id` made of this version; then, with a segment, wait
    /// while the job is far enough ahead, where the device plays it, or let
    /// go of the job at its last. False when the job is to make no more of
    /// it.
    fn store(&self, id: u64, product: Product) -> bool {
        let mut states = self.lock();
        let state = &mut states.versions[self.number];
        let Some(job) = state.running(id) else {
            return false;
        };
        match product {
            Product::Init(bytes) => {
                state.init.get_or_insert_with(|| Arc::new(bytes));
            }
            Product::Failed(err) => {
                log::debug!("a version isn't made with the one the device plays: {err}");
                self.end(&mut states, id, Some(err.to_string()));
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
                state.keep_within(self.cast.budget, segment);
                self.cast.changed.notify_all();
                loop {
                    let state = &mut states.versions[self.number];
                    let wanted = state.wanted;
                    let Some(until) = state.running(id).map(|job| job.until) else {
                        break;
                    };
                    match until {
                        Some(until) if segment + 1 >= until => self.let_go(&mut states),
                        Some(_) => break,
                        None if segment < wanted + AHEAD => break,
                        None => {
                            let _rests = self.cuts().resting();
                            states = sync::wait(&self.cast.changed, states);
                        }
                    }
                }
            }
        }
        self.cast.changed.notify_all();
        states.versions[self.number].running(id).is_some()
    }
}

impl Versions {
    /// Make `parts`, each a version from the segment it says on, till each
    /// says to stop, or `stop` is set.
    fn run(&self, parts: &[Part], stop: &Arc<AtomicBool>) {
        let result = sync::unwound("making segments", || {
            let mut delivers: Vec<_> = (parts.iter())
                .map(|part| move |product: Product| part.vod.store(part.id, product))
                .collect();
            let mut makings: Vec<Making<'_>> = (parts.iter().zip(&mut delivers))
                .map(|(part, deliver)| Making {
                    media: part.vod.media(),
                    from: part.from,
                    stop: &part.stop,
                    deliver,
                })
                .collect();
            (self.make)(&self.cuts, stop, &mut makings)
        });
        let failed = result.err().map(|err| err.to_string());
        let mut states = lock(&self.states);
        for part in parts {
            if let Some(why) = &failed
                && states.versions[part.vod.number].running(part.id).is_some()
            {
                log::warn!("making segments from {} failed: {why}", part.from);
            }
            part.vod.end(&mut states, part.id, failed.clone());
        }
    }
}

/// What the tests see of a version.
#[cfg(test)]
impl Vod {
    /// One version alone.
    pub(crate) fn new(media: Arc<Media>, cuts: &Arc<Cuts>) -> Self {
        Self::versions([media], cuts).remove(0)
    }

    /// The segment that the device asked for last.
    pub(crate) fn wanted(&self) -> usize {
        self.lock().versions[self.number].wanted
    }

    /// The number of the version the device plays, once it plays one.
    pub(crate) fn played(&self) -> Option<usize> {
        self.lock().playing.map(|playing| playing.version)
    }

    /// How many times a request has waited.
    pub(crate) fn waits(&self) -> usize {
        self.lock().versions[self.number].waits
    }

    /// Whether a job makes any of its segments from `segment` on.
    pub(crate) fn makes_past(&self, segment: usize) -> bool {
        let states = self.lock();
        (states.versions[self.number].job.as_ref())
            .is_some_and(|job| job.until.is_none_or(|until| until > segment))
    }

    /// Once no job makes its segments.
    pub(crate) fn idle(&self) {
        let mut states = self.lock();
        while states.versions[self.number].job.is_some() {
            states = sync::wait(&self.cast.changed, states);
        }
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
