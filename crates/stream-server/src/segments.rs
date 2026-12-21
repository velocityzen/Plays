//! Where a file's HLS segments start. Copied video can only be cut at its
//! own keyframes, so segments start at the first keyframe at least the
//! target length after the last start, read from the file's index or, where
//! it lists too few, found by reading the file as its segments are served:
//! there, where none comes before a segment would be longer than copied
//! video's may be, at the frame that would make it so. Re-encoded video,
//! and sound alone, are cut every target length, re-encoded video with a
//! keyframe made there.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread;
use std::time::Duration;

use ffmpeg::ffi;
use ffmpeg::format::context::Input;
use ffmpeg_next as ffmpeg;
use network::lock;

use crate::Error;
use crate::media::{self, MediaInfo, Opener, Source};
use crate::plan::{Plan, VideoPlan};
use crate::playlist::Extent;
use crate::profile::Container;
use crate::sync;

/// The most segments a file is cut into, a week of six-second ones: a
/// broken or crafted file can claim to last for ever.
pub(crate) const MOST_SEGMENTS: usize = 100_000;
/// The longest a segment of copied video may be, in segment lengths:
/// video with keyframes further apart than this is re-encoded, since all
/// of a segment is held at once; where it isn't, or they're found to be
/// only past where a scan looks first, it's cut between them.
pub(crate) const LONGEST_COPIED: f64 = 5.0;
/// How much of a file a scan reads, in segment lengths, before its
/// keyframes are taken as close enough to copy the video.
const LOOKED_AT: f64 = 10.0;
/// How long a wait for a scan to read far enough goes before it looks
/// whether it's been called off: what calls it off can't wake it.
const LOOK: Duration = Duration::from_millis(50);

/// Which timestamp a keyframe is known by: MP4's index holds decoding
/// times, Matroska's (and a scan) presentation times.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Domain {
    Pts,
    Dts,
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
    pub fn len(&self) -> usize {
        self.starts.len()
    }

    pub fn start(&self, segment: usize) -> f64 {
        self.starts[segment]
    }

    pub fn end_of(&self, segment: usize) -> f64 {
        self.starts.get(segment + 1).copied().unwrap_or(self.end)
    }

    pub fn duration(&self, segment: usize) -> f64 {
        (self.end_of(segment) - self.start(segment)).max(0.0)
    }

    /// How long the longest segment is.
    pub fn longest(&self) -> f64 {
        (0..self.len())
            .map(|segment| self.duration(segment))
            .fold(0.0_f64, f64::max)
    }

    /// The longest segment, rounded up, as HLS's target duration.
    pub fn target(&self) -> u64 {
        self.longest().max(1.0).ceil() as u64
    }

    /// Whether segment `segment` starts with a frame that isn't a
    /// keyframe.
    pub fn forced(&self, segment: usize) -> bool {
        self.forced.binary_search(&segment).is_ok()
    }

    /// Start a segment at keyframe `key`, at `time`, where it's at least
    /// `target` after the last one's start and there's room for one more:
    /// whether it did.
    fn cut_at(&mut self, key: i64, time: f64, target: f64) -> bool {
        if self.len() == MOST_SEGMENTS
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
        Err(stream) => Cuts::scan(source, media, stream, target),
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
        if timeline.len() == MOST_SEGMENTS {
            break;
        }
        timeline.cut_at(key, key as f64 * time_base, target);
    }
    timeline.end = end.max(timeline.starts.last().copied().unwrap_or(media.start));
    Ok(timeline)
}

/// Where a file's segments end: where it says it does, if it doesn't
/// claim more than the most segments.
fn end(media: &MediaInfo, target: f64) -> f64 {
    let claimed = media.duration.unwrap_or(0.0);
    media.start + claimed.min(MOST_SEGMENTS as f64 * target).max(0.0)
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
    /// Stops the scan.
    stop: Arc<AtomicBool>,
}

struct Found {
    timeline: Timeline,
    /// Whether all are found.
    done: bool,
    /// When the video the scan read last shows, in seconds.
    read: f64,
    /// How many each job waiting for more knows, for the tests to see.
    #[cfg(test)]
    waiting: Vec<usize>,
    /// How many times one asked for the longest at first waited, for the
    /// tests to see.
    #[cfg(test)]
    looked: usize,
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
    /// All of them, known at once.
    pub fn whole(timeline: Timeline) -> Arc<Self> {
        Arc::new(Self::new(timeline, true, false, 0.0, 0.0))
    }

    fn new(timeline: Timeline, done: bool, scanned: bool, start: f64, target: f64) -> Self {
        Self {
            found: Mutex::new(Found {
                read: start,
                timeline,
                done,
                #[cfg(test)]
                waiting: Vec::new(),
                #[cfg(test)]
                looked: 0,
            }),
            changed: Condvar::new(),
            scanned,
            start,
            target,
            stop: Arc::default(),
        }
    }

    /// Copied video stream `stream`'s, found by reading `source` on a
    /// thread of its own, which ends once all are found or nothing holds
    /// them. With no keyframes found, the video is cut every `target`
    /// seconds, as where it's re-encoded.
    pub fn scan(
        (source, opener): (&Source, &Opener),
        media: &MediaInfo,
        stream: usize,
        target: f64,
    ) -> Arc<Self> {
        let timeline = Timeline {
            starts: Vec::new(),
            end: media.start,
            keyframes: Some((Vec::new(), Domain::Pts)),
            forced: Vec::new(),
        };
        let cuts = Arc::new(Self::new(timeline, false, true, media.start, target));
        let held = Arc::downgrade(&cuts);
        let stop = Arc::clone(&cuts.stop);
        let (source, opener, end) = (source.clone(), opener.clone(), end(media, target));
        let spawned = thread::Builder::new()
            .name("stream-server keyframes".into())
            .spawn(move || {
                let scanned = sync::unwound("finding keyframes", || {
                    scan(&held, (&source, &opener), stream, target, &stop)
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

    /// Stop finding them, for good.
    pub fn close(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Stop a job that's given `stop`, waking it where it waits for the
    /// scan.
    pub fn stop(&self, stop: &AtomicBool) {
        // Set under the lock it's looked at under before a job waits.
        let _found = lock(&self.found);
        stop.store(true, Ordering::Relaxed);
        self.changed.notify_all();
    }

    /// The segments playlists list, as far as they're known.
    pub fn listed(&self) -> usize {
        lock(&self.found).listed()
    }

    /// Where listed segment `segment` starts and ends.
    pub fn span(&self, segment: usize) -> Option<(f64, f64)> {
        let found = lock(&self.found);
        let timeline = &found.timeline;
        (segment < found.listed()).then(|| (timeline.start(segment), timeline.end_of(segment)))
    }

    /// `list` given those found so far and how much of them playlists
    /// list.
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

    /// How long the longest segment is. A scan's, of those in the first
    /// `LOOKED_AT` segment lengths of the file, the one it's in as long as
    /// it's read: waiting for it to read that far, find one too long to
    /// copy, or end, unless `cancel` is set first.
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
            || found.read - self.start >= self.target * LOOKED_AT;
        (known || called_off).then_some(longest)
    }

    /// A copy of those found so far, for a job.
    pub fn known(&self) -> Known<'_> {
        let found = lock(&self.found);
        Known {
            cuts: self,
            timeline: found.timeline.clone(),
            done: found.done,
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
}

impl Known<'_> {
    /// Whether where segment `segment` ends is known, as the next one's
    /// start or with all found, waiting for the scan to find it: false if
    /// stopped first, by `Cuts::stop` with `stop`.
    pub fn reach(&mut self, segment: usize, stop: &AtomicBool) -> bool {
        self.until(stop, |known| known.timeline.len() > segment + 1)
    }

    /// Whether where segment `segment` ends is known now, as `reach` says,
    /// and it's one of the media's.
    pub fn reached(&self, segment: usize) -> bool {
        let count = self.timeline.len();
        count > segment + 1 || (self.done && count > segment)
    }

    /// Whether all are found, waiting for them: false if stopped first, by
    /// `Cuts::stop` with `stop`.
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
            {
                found.waiting.push(known);
                cuts.changed.notify_all();
            }
            while !more(&found) {
                found = sync::wait(&cuts.changed, found);
            }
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
/// is set, the file ends, or nothing holds them.
fn scan(
    held: &Weak<Cuts>,
    (source, opener): (&Source, &Opener),
    stream: usize,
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
            break;
        };
        if media::stopping(stop) {
            break;
        }
        let time = at as f64 * time_base;
        let mut found = lock(&cuts.found);
        found.read = time;
        let timeline = &mut found.timeline;
        if timeline.frame(at, time, packet.is_key(), target) {
            cuts.changed.notify_all();
        }
        if timeline.len() == MOST_SEGMENTS {
            break;
        }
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
