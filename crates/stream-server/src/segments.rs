//! The start times of the HLS segments of a file.
//!
//! Copied video can start a segment only at one of its keyframes. The server
//! finds them in the playlist of an HLS source or in the index of the file. If
//! these have too few, a thread reads the file and finds them (a scan). If two
//! keyframes are too far apart, the server cuts the video between them.
//!
//! Re-encoded video and sound have segments of equal length. The encoder makes
//! a keyframe at the start of each segment.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread;
use std::time::Duration;

use ffmpeg::ffi;
use ffmpeg::format::context::Input;
use ffmpeg_next as ffmpeg;
use network::lock;

use crate::Error;
use crate::media::{self, Listed, MediaInfo, Opener, Source};
use crate::plan::{Plan, VideoPlan};
use crate::playlist::Extent;
use crate::profile::Container;
use crate::sync;

/// The most segments a file is cut into, a week of six-second ones: a
/// broken or crafted file can claim to last for ever.
pub(crate) const MAX_SEGMENTS: usize = 100_000;
/// The longest a segment of copied video may be, in segment lengths:
/// video with keyframes further apart than this is re-encoded, since all
/// of a segment is held at once; where it isn't, or they're found to be
/// only past where a scan looks first, it's cut between them.
pub(crate) const LONGEST_COPIED: f64 = 5.0;
/// How much of a file a scan reads, in segment lengths, before its
/// keyframes are taken as close enough to copy the video.
const LOOKED_AT: f64 = 10.0;
/// How many segments a scan of what comes over a network finds before then,
/// for its keyframes to be taken so: no more is waited for.
const LOOKED_AT_FAR: usize = 2;
/// How far from where its playlist lists it, as its lengths are rounded, a
/// segment's first keyframe is still taken as its, in seconds.
pub(crate) const NEAR: f64 = 0.25;
/// How long a wait for a scan to read far enough goes before it looks
/// whether it's been called off: what calls it off can't wake it.
const LOOK: Duration = Duration::from_millis(50);

/// Which timestamp a keyframe is known by: MP4's index holds decoding
/// times, Matroska's (and a scan) presentation times. A playlist lists about
/// when each segment's first keyframe shows: it's known by `NEAR` before
/// then, as the first there or past it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Domain {
    Pts,
    Dts,
    Listed,
}

/// The segments of a file, in seconds of its timeline.
#[derive(Clone, Debug)]
pub(crate) struct Timeline {
    /// Each segment's start; the next one's start is its end.
    pub starts: Vec<f64>,
    /// Where the last segment ends.
    pub end: f64,
    /// For copied video: the keyframe each segment starts with, in the
    /// video stream's time base and `domain`, to seek to exactly.
    pub keyframes: Option<(Vec<i64>, Domain)>,
    /// Those of copied video, in order, that start with a frame that isn't
    /// a keyframe, there as no keyframe came before they'd be too long: by
    /// its timestamp in `keyframes`.
    pub forced: Vec<usize>,
}

impl Timeline {
    /// Returns the number of segments.
    pub fn len(&self) -> usize {
        self.starts.len()
    }

    /// Returns the start of a segment in seconds.
    pub fn start(&self, segment: usize) -> f64 {
        self.starts[segment]
    }

    /// Returns the end of a segment in seconds.
    pub fn end_of(&self, segment: usize) -> f64 {
        self.starts.get(segment + 1).copied().unwrap_or(self.end)
    }

    /// Returns the duration of a segment in seconds.
    pub fn duration(&self, segment: usize) -> f64 {
        (self.end_of(segment) - self.start(segment)).max(0.0)
    }

    /// Returns the duration of the longest segment in seconds.
    pub fn longest(&self) -> f64 {
        (0..self.len())
            .map(|segment| self.duration(segment))
            .fold(0.0_f64, f64::max)
    }

    /// Returns the HLS target duration in seconds: the longest segment,
    /// rounded up, and at least 1.
    pub fn target(&self) -> u64 {
        self.longest().max(1.0).ceil() as u64
    }

    /// Returns `true` if a segment starts with a frame that is not a keyframe.
    pub fn forced(&self, segment: usize) -> bool {
        self.forced.binary_search(&segment).is_ok()
    }

    /// Start a segment at keyframe `key`, at `time`, where it's at least
    /// `target` after the last one's start and there's room for one more:
    /// whether it did.
    fn cut_at(&mut self, key: i64, time: f64, target: f64) -> bool {
        if self.len() == MAX_SEGMENTS
            || self
                .starts
                .last()
                .is_some_and(|last| time - last < target - 1e-3)
        {
            return false;
        }
        self.starts.push(time);
        if let Some((keys, _)) = &mut self.keyframes {
            keys.push(key);
        }
        true
    }

    /// Start a segment at copied video's frame `at`, at `time`, not a
    /// keyframe, where the last would be longer than `longest` and there's
    /// room for one more: whether it did.
    fn force_at(&mut self, at: i64, time: f64, longest: f64) -> bool {
        let long = self
            .starts
            .last()
            .is_some_and(|last| time - last > longest + 1e-3);
        if !long || !self.cut_at(at, time, 0.0) {
            return false;
        }
        self.forced.push(self.len() - 1);
        true
    }

    /// The picture shows nothing new from `from` to `to`, in seconds of a
    /// stream in `time_base`: where a segment would be longer than copied
    /// video's may be, one starts every `target` meanwhile, for the sound.
    /// Whether any does.
    fn still(&mut self, (from, to): (f64, f64), time_base: f64, target: f64) -> bool {
        let Some(&last) = self.starts.last() else {
            return false;
        };
        let count = self.len();
        if to - last > target * LONGEST_COPIED + 1e-3 {
            let mut next = (last + target).max(from + NEAR);
            while next + target <= to && self.cut_at((next / time_base).ceil() as i64, next, 0.0) {
                self.forced.push(self.len() - 1);
                next += target;
            }
        }
        self.len() > count
    }

    /// Start a segment at copied video's frame `at`, at `time`, a keyframe
    /// if `key`, as a scan reads it for segments `target` long: whether it
    /// did.
    fn frame(&mut self, at: i64, time: f64, key: bool, target: f64) -> bool {
        if key {
            self.cut_at(at, time, target)
        } else {
            self.force_at(at, time, target * LONGEST_COPIED)
        }
    }
}

/// The segments for `plan`, each about `target` seconds long: copied
/// video's found by reading `source` as they're served, where the file's
/// index doesn't list its keyframes.
pub(crate) fn cuts(
    input: &mut Input,
    media: &MediaInfo,
    plan: &Plan,
    target: f64,
    source: (&Source, &Opener),
) -> Arc<Cuts> {
    match timeline(input, media, plan, target) {
        Ok(timeline) => Cuts::whole(timeline),
        Err(stream) => Cuts::scan(source, media, (stream, plan.audio.is_some()), target),
    }
}

/// The segments for `plan`, each about `target` seconds long; or, for
/// copied video whose keyframes the file's index doesn't list, its stream,
/// to find them by reading it. An index that ends further from the end
/// than a segment of copied video may be long is taken as not listing
/// them: Matroska with no index of its own lists those read as the file
/// was opened.
pub(crate) fn timeline(
    input: &mut Input,
    media: &MediaInfo,
    plan: &Plan,
    target: f64,
) -> Result<Timeline, usize> {
    let end = end(media, target);
    let copied = match plan.video {
        Some(VideoPlan::Copy { stream, .. }) => input
            .stream(stream)
            .map(|found| (stream, f64::from(found.time_base()))),
        _ => None,
    };
    let Some((stream, time_base)) = copied else {
        return Ok(every(media.start, end, target));
    };
    let keys = indexed_keyframes(input, stream);
    let covers = |last: &i64| *last as f64 * time_base >= end - target * LONGEST_COPIED;
    if keys.len() < 2 || !keys.last().is_some_and(covers) {
        return Err(stream);
    }
    let domain = if media.container == Container::Mp4 {
        Domain::Dts
    } else {
        Domain::Pts
    };
    let mut timeline = Timeline {
        starts: Vec::new(),
        end,
        keyframes: Some((Vec::new(), domain)),
        forced: Vec::new(),
    };
    for key in keys {
        if timeline.len() == MAX_SEGMENTS {
            break;
        }
        timeline.cut_at(key, key as f64 * time_base, target);
    }
    timeline.end = end.max(timeline.starts.last().copied().unwrap_or(media.start));
    Ok(timeline)
}

/// The segments for `plan`, each about `target` seconds long, of copied
/// video of an HLS stream: started where some of its own do, as its playlist
/// lists them. None for video that isn't copied, or where they may not start
/// with keyframes, or are too long.
pub(crate) fn listed(
    input: &mut Input,
    listed: &Listed,
    media: &MediaInfo,
    plan: &Plan,
    target: f64,
) -> Option<Arc<Cuts>> {
    let Some(VideoPlan::Copy { stream, .. }) = plan.video else {
        return None;
    };
    let longest = target * LONGEST_COPIED;
    if listed.starts.get(1).is_some_and(|next| *next > longest) {
        return None;
    }
    let (time_base, frame) = {
        let found = input.stream(stream)?;
        let rate = f64::from(found.avg_frame_rate());
        let frame = if rate >= 1.0 { rate.recip() } else { 0.0 };
        (f64::from(found.time_base()), frame)
    };
    set_discard(input, Some(stream));
    let origin = origin(input, (stream, time_base), listed, media.start);
    set_discard(input, None);
    let origin = origin?;
    let mut timeline = Timeline {
        starts: Vec::new(),
        end: 0.0,
        keyframes: Some((Vec::new(), Domain::Listed)),
        forced: Vec::new(),
    };
    let mut last = f64::NEG_INFINITY;
    for start in &listed.starts {
        // Its keyframe couldn't be told from the one before.
        let close = start - last < 2.0 * NEAR;
        last = *start;
        if !close {
            let time = origin + start;
            let key = ((time - NEAR) / time_base).round() as i64;
            // Half a frame before, as what it lists can be a little off.
            timeline.cut_at(key, time - frame / 2.0, target);
        }
    }
    timeline.end = end(media, target).max(*timeline.starts.last()?);
    (timeline.longest() <= longest).then(|| Cuts::whole(timeline))
}

/// When the first keyframe of video `stream` shows, in seconds, read from
/// `input` as opened, where its segments start as `listed`: where it's the
/// video's first frame, by `start`, where the media starts, the next isn't
/// too close to be told from it, and the second segment starts with one too.
/// That's looked at where the playlist doesn't say so, or lists whole
/// seconds alone, which may be rounded: then it's to be there exactly.
fn origin(
    input: &mut Input,
    (stream, time_base): (usize, f64),
    listed: &Listed,
    start: f64,
) -> Option<f64> {
    let whole = listed.starts.iter().all(|start| start.fract() == 0.0);
    let next = (listed.starts.get(1)).filter(|_| whole || !listed.independent);
    let off = if whole { 1e-3 } else { 0.1 };
    let mut origin = None;
    let mut packet = ffmpeg::Packet::empty();
    loop {
        packet.read(input).ok()?;
        if packet.stream() != stream {
            continue;
        }
        let shows = packet.pts().or(packet.dts())? as f64 * time_base;
        let decodes = packet.dts().map_or(shows, |dts| dts as f64 * time_base);
        let Some(origin) = origin else {
            if !packet.is_key() || (shows - start).abs() > 2.0 * NEAR {
                return None;
            }
            origin = Some(shows);
            continue;
        };
        let key = packet.is_key().then_some(shows - origin);
        if key.is_some_and(|key| key < 2.0 * NEAR) {
            return None;
        }
        let read = decodes - origin;
        match next {
            Some(next) if key.is_some_and(|key| (key - next).abs() <= off) => return Some(origin),
            Some(next) if read > next + off => return None,
            None if read >= 2.0 * NEAR => return Some(origin),
            _ => {}
        }
    }
}

/// Where a file's segments end: where it says it does, if it doesn't
/// claim more than the most segments.
fn end(media: &MediaInfo, target: f64) -> f64 {
    let claimed = media.duration.unwrap_or(0.0);
    media.start + claimed.min(MAX_SEGMENTS as f64 * target).max(0.0)
}

/// Segments every `target` seconds, from `start` to `end`.
fn every(start: f64, end: f64, target: f64) -> Timeline {
    let count = ((end - start) / target).ceil().max(1.0) as usize;
    Timeline {
        starts: (0..count).map(|n| start + n as f64 * target).collect(),
        end,
        keyframes: None,
        forced: Vec::new(),
    }
}

/// A file's segments, as they're known: all at once, or found by a scan as
/// it reads the file, the first before the rest.
pub(crate) struct Cuts {
    found: Mutex<Found>,
    changed: Condvar,
    /// Whether a scan finds them: playlists then list those found, and
    /// grow.
    scanned: bool,
    /// Where the file starts, and how long segments are, about, in seconds.
    start: f64,
    target: f64,
    /// Whether what a scan reads comes over a network, which it leaves to
    /// the jobs while any reads.
    far: bool,
    /// Stops the scan.
    stop: Arc<AtomicBool>,
}

struct Found {
    timeline: Timeline,
    /// Whether all are found.
    done: bool,
    /// When the video the scan read last shows, in seconds.
    read: f64,
    /// How many jobs read the source now.
    reading: usize,
    /// How many each job waiting for more knows, for the tests to see.
    #[cfg(test)]
    waiting: Vec<usize>,
    /// How many times one asked for the longest at first waited, for the
    /// tests to see.
    #[cfg(test)]
    looked: usize,
    /// How many times the scan waited for the jobs, for the tests to see.
    #[cfg(test)]
    yielded: usize,
}

impl Found {
    /// Those a playlist lists: those found, but the last while more are to
    /// be found, whose end isn't known.
    fn listed(&self) -> usize {
        if self.done {
            self.timeline.len()
        } else {
            self.timeline.len().saturating_sub(1)
        }
    }
}

impl Cuts {
    /// Creates the cuts from a complete timeline.
    pub fn whole(timeline: Timeline) -> Arc<Self> {
        Arc::new(Self::new(timeline, true, false, 0.0, 0.0))
    }

    fn new(timeline: Timeline, done: bool, scanned: bool, start: f64, target: f64) -> Self {
        Self {
            found: Mutex::new(Found {
                read: start,
                reading: 0,
                timeline,
                done,
                #[cfg(test)]
                waiting: Vec::new(),
                #[cfg(test)]
                looked: 0,
                #[cfg(test)]
                yielded: 0,
            }),
            changed: Condvar::new(),
            scanned,
            start,
            target,
            far: false,
            stop: Arc::default(),
        }
    }

    /// Starts a thread that reads the source to find the keyframes of a video
    /// stream.
    ///
    /// `target` is the length of a segment in seconds. `sound` tells if the
    /// cast also has sound. If the thread finds no keyframes, the segments
    /// have equal lengths. For a source on the network, the thread reads only
    /// while no job reads. It ends when it finds all segments, or when the
    /// cuts are dropped.
    pub fn scan(
        (source, opener): (&Source, &Opener),
        media: &MediaInfo,
        (stream, sound): (usize, bool),
        target: f64,
    ) -> Arc<Self> {
        let timeline = Timeline {
            starts: Vec::new(),
            end: media.start,
            keyframes: Some((Vec::new(), Domain::Pts)),
            forced: Vec::new(),
        };
        let mut cuts = Self::new(timeline, false, true, media.start, target);
        cuts.far = matches!(source, Source::Stream { .. });
        let cuts = Arc::new(cuts);
        let held = Arc::downgrade(&cuts);
        let stop = Arc::clone(&cuts.stop);
        let (source, opener, end) = (source.clone(), opener.clone(), end(media, target));
        let spawned = thread::Builder::new()
            .name("stream-server keyframes".into())
            .spawn(move || {
                let scanned = sync::unwound("finding keyframes", || {
                    let sound = sound.then_some(end);
                    scan(&held, (&source, &opener), (stream, sound), target, &stop)
                });
                if let Err(err) = scanned {
                    log::warn!("{}: {err}", source.location());
                }
                if let Some(cuts) = held.upgrade() {
                    cuts.finish(end);
                }
            });
        if let Err(err) = spawned {
            log::warn!("can't look for keyframes: {err}");
            cuts.finish(end);
        }
        cuts
    }

    /// All are found, the file ending at `end`.
    fn finish(&self, end: f64) {
        let mut found = lock(&self.found);
        if found.done {
            return;
        }
        let timeline = &mut found.timeline;
        match timeline.starts.last() {
            Some(last) => timeline.end = end.max(*last),
            None => *timeline = every(self.start, end, self.target),
        }
        found.done = true;
        self.changed.notify_all();
    }

    /// Stops the scan for good.
    pub fn close(&self) {
        self.stop(&self.stop);
    }

    /// Marks that a job does not read the source, until the result is dropped.
    ///
    /// A scan over the network can continue during this time.
    pub fn resting(&self) -> Resting<'_> {
        self.reads(-1);
        Resting(self)
    }

    /// `more` jobs read the source now.
    fn reads(&self, more: isize) {
        let mut found = lock(&self.found);
        found.reading = found.reading.saturating_add_signed(more);
        self.changed.notify_all();
    }

    /// Sets the stop flag of a job, and wakes the job if it waits for the
    /// scan.
    pub fn stop(&self, stop: &AtomicBool) {
        // Set under the lock it's looked at under before a job waits.
        let _found = lock(&self.found);
        stop.store(true, Ordering::Relaxed);
        self.changed.notify_all();
    }

    /// Returns the number of segments that the playlists list now.
    pub fn listed(&self) -> usize {
        lock(&self.found).listed()
    }

    /// Returns the start and the end of a segment in seconds.
    ///
    /// Returns `None` if the playlists do not list the segment.
    pub fn span(&self, segment: usize) -> Option<(f64, f64)> {
        let found = lock(&self.found);
        let timeline = &found.timeline;
        (segment < found.listed()).then(|| (timeline.start(segment), timeline.end_of(segment)))
    }

    /// Calls `list` with the current timeline, and with how much of it the
    /// playlists list.
    pub fn read<R>(&self, list: impl FnOnce(&Timeline, Extent) -> R) -> R {
        let found = lock(&self.found);
        let extent = if self.scanned {
            Extent::Found {
                listed: found.listed(),
                ended: found.done,
                target: (self.target * LONGEST_COPIED).ceil() as u64,
            }
        } else {
            Extent::Whole
        };
        list(&found.timeline, extent)
    }

    /// Returns the duration of the longest segment at the start of the file,
    /// in seconds.
    ///
    /// During a scan, the function waits until the thread has read enough of
    /// the file, or finds a segment that is too long. If `cancel` becomes
    /// `true`, the function returns the longest segment so far.
    pub fn longest_at_first(&self, cancel: &AtomicBool) -> f64 {
        let mut found = lock(&self.found);
        loop {
            if let Some(longest) = self.longest_known(&found, cancel.load(Ordering::Relaxed)) {
                return longest;
            }
            #[cfg(test)]
            {
                found.looked += 1;
                self.changed.notify_all();
            }
            found = sync::wait_timeout(&self.changed, found, LOOK);
        }
    }

    /// The longest segment at first, once `found` has it or it's
    /// `called_off`: none while the scan is to read on.
    fn longest_known(&self, found: &Found, called_off: bool) -> Option<f64> {
        let timeline = &found.timeline;
        if found.done {
            return Some(timeline.longest());
        }
        let open = timeline.starts.last().map_or(0.0, |last| found.read - last);
        let longest = timeline.longest().max(open);
        let known = longest > self.target * LONGEST_COPIED
            || found.read - self.start >= self.target * LOOKED_AT
            || (self.far && timeline.len() > LOOKED_AT_FAR);
        (known || called_off).then_some(longest)
    }

    /// Returns a copy of the current timeline for a job.
    ///
    /// The job counts as a reader of the source while it holds the copy.
    pub fn known(&self) -> Known<'_> {
        self.reads(1);
        let found = lock(&self.found);
        Known {
            cuts: self,
            timeline: found.timeline.clone(),
            done: found.done,
            _reads: Reads(self),
        }
    }
}

#[cfg(test)]
impl Cuts {
    /// Found by a scan as far as `timeline`, for other modules' tests.
    pub(crate) fn scanned_as(timeline: Timeline, target: f64) -> Arc<Self> {
        let start = timeline.starts.first().copied().unwrap_or(timeline.end);
        Arc::new(Self::new(timeline, false, true, start, target))
    }

    /// The scan has found as far as `timeline`, and all once `done`.
    pub(crate) fn found_as(&self, timeline: Timeline, done: bool) {
        let mut found = lock(&self.found);
        found.timeline = timeline;
        found.done = done;
        self.changed.notify_all();
    }

    /// Once a job waits for more of them, knowing `known`, however long
    /// that takes.
    pub(crate) fn waiting_knowing(&self, known: usize) {
        let mut found = lock(&self.found);
        while !found.waiting.contains(&known) {
            found = sync::wait(&self.changed, found);
        }
    }

    /// Once no job waits for more of them, however long that takes.
    pub(crate) fn none_waiting(&self) {
        let mut found = lock(&self.found);
        while !found.waiting.is_empty() {
            found = sync::wait(&self.changed, found);
        }
    }

    /// Wait till a job given `stop` is stopped, as a job waiting for the
    /// scan is woken by it.
    pub(crate) fn wait_stopped(&self, stop: &AtomicBool) {
        let mut found = lock(&self.found);
        while !stop.load(Ordering::Relaxed) {
            found = sync::wait(&self.changed, found);
        }
    }
}

impl Drop for Cuts {
    fn drop(&mut self) {
        self.close();
    }
}

/// The segments a job knows of: a copy of those found when it started,
/// taken further as it needs.
pub(crate) struct Known<'a> {
    cuts: &'a Cuts,
    pub timeline: Timeline,
    done: bool,
    _reads: Reads<'a>,
}

/// A job reading the source.
struct Reads<'a>(&'a Cuts);

impl Drop for Reads<'_> {
    fn drop(&mut self) {
        self.0.reads(-1);
    }
}

/// A job reading nothing for now (`Cuts::resting`).
pub(crate) struct Resting<'a>(&'a Cuts);

impl Drop for Resting<'_> {
    fn drop(&mut self) {
        self.0.reads(1);
    }
}

impl Known<'_> {
    /// Waits until the end of a segment is known.
    ///
    /// Returns `false` if the job is stopped first. To stop it, call
    /// `Cuts::stop` with the same `stop` flag.
    pub fn reach(&mut self, segment: usize, stop: &AtomicBool) -> bool {
        self.until(stop, |known| known.timeline.len() > segment + 1)
    }

    /// Returns `true` if the segment exists and its end is known now.
    pub fn reached(&self, segment: usize) -> bool {
        let count = self.timeline.len();
        count > segment + 1 || (self.done && count > segment)
    }

    /// Waits until all segments are known.
    ///
    /// Returns `false` if the job is stopped first, see
    /// [`reach`](Self::reach).
    pub fn all(&mut self, stop: &AtomicBool) -> bool {
        self.until(stop, |_| false)
    }

    /// Whether all are found or it's `enough`, waiting for more till
    /// then: false if stopped first.
    fn until(&mut self, stop: &AtomicBool, enough: impl Fn(&Self) -> bool) -> bool {
        while !self.done && !enough(self) {
            if stop.load(Ordering::Relaxed) {
                return false;
            }
            self.wait(stop);
        }
        true
    }

    /// Take those found since, waiting for more if there are none, till
    /// stopped.
    fn wait(&mut self, stop: &AtomicBool) {
        let cuts = self.cuts;
        let known = self.timeline.len();
        // `stop` is looked at under the lock `Cuts::stop` sets it under:
        // stopped after it looks, the job is woken.
        let more = |found: &Found| {
            found.done || found.timeline.len() != known || stop.load(Ordering::Relaxed)
        };
        let mut found = lock(&cuts.found);
        if !more(&found) {
            #[cfg(test)]
            found.waiting.push(known);
            // It reads nothing meanwhile: the scan is to.
            found.reading = found.reading.saturating_sub(1);
            cuts.changed.notify_all();
            while !more(&found) {
                found = sync::wait(&cuts.changed, found);
            }
            found.reading += 1;
            #[cfg(test)]
            if let Some(at) = found.waiting.iter().position(|&n| n == known) {
                found.waiting.swap_remove(at);
                cuts.changed.notify_all();
            }
        }
        let now = &found.timeline;
        if found.done {
            self.timeline = now.clone();
        } else {
            self.timeline.starts.extend_from_slice(&now.starts[known..]);
            if let (Some((mine, _)), Some((theirs, _))) =
                (&mut self.timeline.keyframes, &now.keyframes)
            {
                mine.extend_from_slice(&theirs[known..]);
            }
            let forced = now.forced.partition_point(|segment| *segment < known);
            self.timeline
                .forced
                .extend_from_slice(&now.forced[forced..]);
        }
        self.done = found.done;
    }
}

/// Read `source` for copied video stream `stream`'s keyframes, giving
/// each that starts a segment to the cuts `held`, and each frame that
/// starts one where no keyframe came before it was too long, until `stop`
/// is set, the file ends, or nothing holds them. With `sound`, till when it
/// says, segments start where the picture stands still too
/// (`Timeline::still`). Over a network, it waits while a job reads.
fn scan(
    held: &Weak<Cuts>,
    (source, opener): (&Source, &Opener),
    (stream, sound): (usize, Option<f64>),
    target: f64,
    stop: &Arc<AtomicBool>,
) -> Result<(), Error> {
    let mut input = opener.open(source, Arc::clone(stop))?;
    let Some(time_base) = input
        .stream(stream)
        .map(|found| f64::from(found.time_base()))
    else {
        return Ok(());
    };
    set_discard(&mut input, Some(stream));
    for (from, packet) in input.packets() {
        let Some(at) = packet
            .pts()
            .or(packet.dts())
            .filter(|_| from.index() == stream)
        else {
            continue;
        };
        let Some(cuts) = held.upgrade() else {
            return Ok(());
        };
        if media::stopping(stop) {
            return Ok(());
        }
        let time = at as f64 * time_base;
        let mut found = lock(&cuts.found);
        let before = std::mem::replace(&mut found.read, time);
        let timeline = &mut found.timeline;
        let still = sound.is_some() && timeline.still((before, time), time_base, target);
        if timeline.frame(at, time, packet.is_key(), target) || still {
            cuts.changed.notify_all();
        }
        if timeline.len() == MAX_SEGMENTS {
            break;
        }
        // What reads it holds them, and rings as it stops.
        while cuts.far && found.reading > 0 && !stop.load(Ordering::Relaxed) {
            #[cfg(test)]
            {
                found.yielded += 1;
                cuts.changed.notify_all();
            }
            found = sync::wait(&cuts.changed, found);
        }
    }
    if let Some(end) = sound
        && let Some(cuts) = held.upgrade()
    {
        let mut found = lock(&cuts.found);
        let read = found.read;
        found.timeline.still((read, end), time_base, target);
    }
    Ok(())
}

/// The keyframes the container's index lists for `stream`, none if it
/// has no stream by that number. Matroska reads its index on the first
/// seek, so seek first.
fn indexed_keyframes(input: &mut Input, stream: usize) -> Vec<i64> {
    let _ = input.seek(0, ..);
    if input.stream(stream).is_none() {
        return Vec::new();
    }
    let mut keys = Vec::new();
    // SAFETY: the input has the stream, by that number; index entries are
    // read while the context is open and not changed meanwhile.
    unsafe {
        let st = *(*input.as_ptr()).streams.add(stream);
        let count = ffi::avformat_index_get_entries_count(st);
        for index in 0..count {
            let entry = ffi::avformat_index_get_entry(st, index);
            if !entry.is_null() && (*entry).flags() & ffi::AVINDEX_KEYFRAME != 0 {
                keys.push((*entry).timestamp);
            }
        }
    }
    keys.sort_unstable();
    keys.dedup();
    keys
}

/// Have the demuxer skip every stream but `keep` (all of them with `None`
/// kept).
pub(crate) fn set_discard(input: &mut Input, keep: Option<usize>) {
    set_discard_all_but(
        input,
        &keep.map_or_else(Vec::new, |keep| vec![keep]),
        keep.is_none(),
    );
}

/// Have the demuxer skip every stream but those in `keep`, or none.
pub(crate) fn set_discard_all_but(input: &mut Input, keep: &[usize], none: bool) {
    // SAFETY: the streams exist while the context is open.
    unsafe {
        let context = &*input.as_ptr();
        for index in 0..context.nb_streams as usize {
            let stream = *context.streams.add(index);
            (*stream).discard = if none || keep.contains(&index) {
                ffi::AVDiscard::AVDISCARD_DEFAULT
            } else {
                ffi::AVDiscard::AVDISCARD_ALL
            };
        }
    }
}

#[cfg(test)]
#[path = "tests/segments_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/segments.rs"]
mod tests;
