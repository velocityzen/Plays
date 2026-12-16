//! Previews: a picture of the frame where the pointer is along a seek
//! bar, a small one, by a decoder of its own on a thread of its own, the
//! file opened again, as prefetching opens it. The latest spot asked for
//! wins: one asked for before it is dropped, or decoded on to it where
//! it's a little ahead. Decoding goes from the keyframe before the spot,
//! where its picture shows first when the spot is far past it, to the
//! frame there, the only one made into a picture, as a scrub's. Pictures
//! made are kept, so a spot shown again shows at once. The decoder is let
//! go of a few seconds after the last spot asked for, and the pictures,
//! and the thread, a while after that. Local files only: a stream isn't
//! read twice.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use ffmpeg::Packet;
use ffmpeg::format::context::Input;
use ffmpeg_next as ffmpeg;
use gpui::RenderImage;
use parking_lot::{Condvar, Mutex};

use super::convert_pixels;
use super::demux::packet_time;
use super::pool;
use super::prefetch;
use super::video::{KEYFRAME_FIRST, Threading, VideoDecoder};
use super::{DecodeOptions, Session, Shared, StreamInfo, VideoFrame, open_input};
use crate::media::clock::Time;
#[cfg(test)]
use crate::media::clock::Wake;
use crate::media::frame_cache::Place;
use crate::media::picture::{Picture, SharedTone, Tone};
use crate::media::source::Source;
use crate::media::still;

/// How many pixels across a picture's longer side is, at most.
pub const LONG_SIDE: u32 = 384;
/// How far past a spot it reads for the frame there, in seconds, before
/// taking it as one that won't decode.
const MISSING_REACH: f64 = 1.0;
/// How much of the pictures it keeps, in bytes.
const KEPT_BYTES: usize = 32 << 20;
/// How long after the last spot asked for it lets go of its decoder, then
/// of its pictures and thread.
const IDLE: Idle = Idle {
    decoder: Duration::from_secs(3),
    pictures: Duration::from_secs(60),
};

#[cfg(test)]
thread_local! {
    /// Whether previews this thread makes from now on look in the frame
    /// cache first, as the app's do.
    static FROM_CACHE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// Whether previews this thread makes from now on look in the frame cache
/// first.
#[cfg(test)]
pub fn from_cache() -> bool {
    FROM_CACHE.get()
}

/// Make previews this thread makes from now on look in the frame cache
/// first, or not.
#[cfg(test)]
pub fn set_from_cache(on: bool) {
    FROM_CACHE.set(on);
}

/// How long after the last spot asked for it lets go of its decoder, then
/// of its pictures and thread.
#[derive(Clone, Copy, Debug)]
struct Idle {
    decoder: Duration,
    pictures: Duration,
}

/// A picture of a frame, and when the frame shows, in seconds.
#[derive(Clone, Debug)]
pub struct Thumbnail {
    pub image: Arc<RenderImage>,
    pub time: f64,
}

/// What shows for a spot.
#[derive(Clone, Debug)]
pub enum Previewed {
    /// Nothing yet: its picture is on its way.
    Coming,
    /// The keyframe before it, while its own frame decodes.
    Near(Thumbnail),
    /// Its frame.
    Exact(Thumbnail),
    /// No picture: it won't decode, or there's nothing to decode it with.
    Nothing,
}

/// A player's previews, stopped once this is let go of.
pub struct Preview {
    control: Arc<Control>,
}

/// Previews of one of a file's video streams, as the player has it now.
#[derive(Clone)]
pub struct Previewing {
    control: Arc<Control>,
    stream: usize,
    pick: u64,
    start: f64,
    end: Option<f64>,
}

struct Control {
    source: Source,
    options: DecodeOptions,
    tone: SharedTone,
    idle: Idle,
    /// Where it reads the time, to tell how long nothing's been asked.
    time: Time,
    /// Where the file's players keep their frames, looked in first.
    cache: Option<Arc<Place>>,
    state: Mutex<State>,
    changed: Condvar,
    stop: AtomicBool,
    /// Whether its decoder is open.
    open: AtomicBool,
    /// How many times it's sought, and what it showed for each spot, as
    /// the spot asked for then.
    #[cfg(test)]
    seeks: std::sync::atomic::AtomicUsize,
    /// How many spots it showed from the frame cache.
    #[cfg(test)]
    cached: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    shown: Mutex<Vec<(u64, Previewed)>>,
    /// How long it takes over each packet it decodes to a spot, for tests
    /// to ask for another while it does.
    #[cfg(test)]
    slowed: Mutex<Duration>,
    /// Till when it takes the time it's slowed by over a packet, while it
    /// does.
    #[cfg(test)]
    taking: Mutex<Option<Instant>>,
    /// The latest time it's read a packet of, in seconds.
    #[cfg(test)]
    furthest: Mutex<f64>,
}

/// A spot asked for: `time`, in the video stream `stream`, the player's
/// pick `pick` of it, of media that `start`s there on its streams'
/// timeline and `end`s, if that's known.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ask {
    time: f64,
    stream: usize,
    pick: u64,
    start: f64,
    end: Option<f64>,
}

struct State {
    asked: Option<Ask>,
    /// Counts each spot asked for.
    changes: u64,
    /// When a spot was last asked for, the same or another.
    last: Instant,
    /// What shows for the spot asked for, at its count.
    result: Option<(u64, Previewed)>,
    kept: Kept,
    /// Whether its thread runs.
    running: bool,
}

impl State {
    /// Whether what shows for the spot asked for is settled.
    fn answered(&self) -> bool {
        matches!(
            &self.result,
            Some((at, Previewed::Exact(_) | Previewed::Nothing)) if *at == self.changes
        )
    }
}

#[cfg(test)]
impl Wake for Control {
    /// Have its thread look again at how long nothing's been asked.
    fn wake(&self) {
        let _state = self.state.lock();
        self.changed.notify_all();
    }
}

impl Preview {
    /// Previews of `source`, decoded as `options` say and converted as its
    /// block's `tone` says, once one's asked for; idle by `time`. From the
    /// frames kept in the cache `cache` joins where it keeps them, its
    /// pictures then kept till it's let go of.
    pub fn new(
        source: Source,
        options: DecodeOptions,
        tone: SharedTone,
        time: Time,
        cache: Option<Arc<Place>>,
    ) -> Self {
        Self::idling(source, options, tone, IDLE, time, cache)
    }

    /// As `new`, letting go of what it holds after `idle`.
    fn idling(
        source: Source,
        options: DecodeOptions,
        tone: SharedTone,
        idle: Idle,
        time: Time,
        cache: Option<Arc<Place>>,
    ) -> Self {
        let last = time.now();
        let control = Arc::new(Control {
            source,
            options,
            tone,
            idle,
            time,
            cache,
            state: Mutex::new(State {
                asked: None,
                changes: 0,
                last,
                result: None,
                kept: Kept::default(),
                running: false,
            }),
            changed: Condvar::new(),
            stop: AtomicBool::new(false),
            open: AtomicBool::new(false),
            #[cfg(test)]
            seeks: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            cached: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            shown: Mutex::new(Vec::new()),
            #[cfg(test)]
            slowed: Mutex::new(Duration::ZERO),
            #[cfg(test)]
            taking: Mutex::new(None),
            #[cfg(test)]
            furthest: Mutex::new(0.0),
        });
        #[cfg(test)]
        {
            let waiting: Arc<dyn Wake> = control.clone();
            control.time.wakes(Arc::downgrade(&waiting));
        }
        Self { control }
    }

    /// Previews of video stream `stream`, of media that `start`s there on
    /// its streams' timeline and `end`s, if that's known.
    pub fn of(&self, stream: usize, pick: u64, start: f64, end: Option<f64>) -> Previewing {
        Previewing {
            control: self.control.clone(),
            stream,
            pick,
            start,
            end,
        }
    }

    /// Whether its thread runs, and whether its decoder is open.
    #[cfg(debug_assertions)]
    pub fn activity(&self) -> (bool, bool) {
        let running = self.control.state.lock().running;
        (running, self.control.open.load(Ordering::Relaxed))
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.control.stop.store(true, Ordering::Relaxed);
        let _state = self.control.state.lock();
        self.control.changed.notify_all();
    }
}

impl Previewing {
    /// What shows for the frame at `time`, asked for from now on in place
    /// of any spot before it: its picture, kept or made, or what shows
    /// while it's made.
    pub fn at(&self, time: f64) -> Previewed {
        let control = &self.control;
        if control.stopped() {
            return Previewed::Nothing;
        }
        let ask = Ask {
            time,
            stream: self.stream,
            pick: self.pick,
            start: self.start,
            end: self.end,
        };
        let now = control.time.now();
        let mut state = control.state.lock();
        state.last = now;
        if state.asked != Some(ask) {
            state.asked = Some(ask);
            state.changes += 1;
            let tone = control.tone.get();
            let changes = state.changes;
            state.result = (state.kept.find(ask.stream, tone, time))
                .map(|kept| (changes, Previewed::Exact(kept)));
            control.changed.notify_all();
        }
        if !state.running && !state.answered() {
            state.running = control.spawn();
            if !state.running {
                state.result = Some((state.changes, Previewed::Nothing));
            }
        }
        match &state.result {
            Some((at, previewed)) if *at == state.changes => previewed.clone(),
            _ => Previewed::Coming,
        }
    }

    /// Whether its decoder is open.
    #[cfg(test)]
    pub fn holds_decoder(&self) -> bool {
        self.control.open.load(Ordering::Relaxed)
    }

    /// Whether its thread runs.
    #[cfg(test)]
    pub fn is_running(&self) -> bool {
        self.control.state.lock().running
    }

    /// How many pictures it keeps.
    #[cfg(test)]
    pub fn kept(&self) -> usize {
        self.control.state.lock().kept.pictures.len()
    }

    /// How many times it's sought.
    #[cfg(test)]
    pub fn seeks(&self) -> usize {
        self.control.seeks.load(Ordering::Relaxed)
    }

    /// How many spots it showed from the frame cache.
    #[cfg(test)]
    pub fn cached(&self) -> usize {
        self.control.cached.load(Ordering::Relaxed)
    }

    /// What it showed for each spot, as the spot asked for then, counted.
    #[cfg(test)]
    fn shown(&self) -> Vec<(u64, Previewed)> {
        self.control.shown.lock().clone()
    }

    /// The latest time it's read a packet of, in seconds.
    #[cfg(test)]
    fn furthest(&self) -> f64 {
        *self.control.furthest.lock()
    }

    /// Take `each` over each packet decoded to a spot from now on.
    #[cfg(test)]
    fn slow(&self, each: Duration) {
        *self.control.slowed.lock() = each;
    }

    /// Whether it takes the time it's slowed by over a packet now, and
    /// goes on only once its time moves on: its time has yet to come.
    #[cfg(test)]
    fn taking(&self) -> bool {
        let now = self.control.time.now();
        self.control.taking.lock().is_some_and(|until| until > now)
    }
}

impl Control {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Take the time a test slowed it by over a packet, if any.
    #[cfg(test)]
    fn take_slowed(&self) {
        let slowed = *self.slowed.lock();
        if slowed.is_zero() {
            return;
        }
        let until = self.time.now() + slowed;
        *self.taking.lock() = Some(until);
        crate::testing::changed();
        self.time.sleep_until(until);
        *self.taking.lock() = None;
    }

    /// Start its thread: whether it started.
    fn spawn(self: &Arc<Self>) -> bool {
        let control = self.clone();
        let spawned = thread::Builder::new()
            .name(format!("preview {}", self.source.name()))
            .spawn(move || {
                control.tone.follow();
                Previewer::new(control).run();
            });
        spawned
            .inspect_err(|err| log::warn!("couldn't start previewing: {err}"))
            .is_ok()
    }

    /// The spot asked for now, if it's another than the one counted
    /// `changes`, with its count; or none, stopped.
    fn changed(&self, changes: u64) -> Option<Option<(Ask, u64)>> {
        if self.stopped() {
            return Some(None);
        }
        let state = self.state.lock();
        (state.changes != changes).then(|| state.asked.map(|ask| (ask, state.changes)))
    }

    /// Show `previewed` for the spot counted `changes`, if it's still the
    /// one asked for. A frame's picture is kept either way, as made for
    /// video stream `stream`, a frame `duration` long.
    fn show(&self, changes: u64, previewed: Previewed, kept: Option<(usize, f64)>) {
        let tone = self.tone.get();
        let mut state = self.state.lock();
        if let (Previewed::Exact(thumbnail), Some((stream, duration))) = (&previewed, kept) {
            state.kept.keep(stream, tone, duration, thumbnail.clone());
        }
        if state.changes == changes {
            #[cfg(test)]
            self.shown.lock().push((changes, previewed.clone()));
            state.result = Some((changes, previewed));
        }
        #[cfg(test)]
        crate::testing::changed();
    }
}

/// The pictures made, least lately shown first.
#[derive(Default)]
struct Kept {
    pictures: VecDeque<KeptPicture>,
    bytes: usize,
}

struct KeptPicture {
    stream: usize,
    tone: Tone,
    duration: f64,
    thumbnail: Thumbnail,
}

impl KeptPicture {
    fn bytes(&self) -> usize {
        image_bytes(&self.thumbnail.image)
    }

    /// Whether it's the frame that shows at `time` in video stream
    /// `stream`, as made with `tone`.
    fn shows(&self, stream: usize, tone: Tone, time: f64) -> bool {
        let at = self.thumbnail.time;
        self.stream == stream && self.tone == tone && at <= time && time < at + self.duration
    }
}

impl Kept {
    /// The picture of the frame that shows at `time` in video stream
    /// `stream`, as made with `tone`, if it's kept: now the latest shown.
    fn find(&mut self, stream: usize, tone: Tone, time: f64) -> Option<Thumbnail> {
        let index = (self.pictures.iter()).position(|kept| kept.shows(stream, tone, time))?;
        let kept = self.pictures.remove(index)?;
        let thumbnail = kept.thumbnail.clone();
        self.pictures.push_back(kept);
        Some(thumbnail)
    }

    /// Keep `thumbnail`, of a frame `duration` long in video stream
    /// `stream`, made with `tone`, letting go of those least lately shown
    /// past its bound.
    fn keep(&mut self, stream: usize, tone: Tone, duration: f64, thumbnail: Thumbnail) {
        let time = thumbnail.time;
        if let Some(index) = (self.pictures.iter()).position(|kept| {
            kept.stream == stream && kept.tone == tone && kept.thumbnail.time == time
        }) && let Some(old) = self.pictures.remove(index)
        {
            self.bytes -= old.bytes();
        }
        let kept = KeptPicture {
            stream,
            tone,
            duration,
            thumbnail,
        };
        self.bytes += kept.bytes();
        self.pictures.push_back(kept);
        while self.bytes > KEPT_BYTES
            && let Some(old) = self.pictures.pop_front()
        {
            self.bytes -= old.bytes();
        }
    }

    fn clear(&mut self) {
        self.pictures.clear();
        self.bytes = 0;
    }
}

/// The bytes `image`'s pixels take.
fn image_bytes(image: &RenderImage) -> usize {
    let size = image.size(0);
    size.width.0.max(0) as usize * size.height.0.max(0) as usize * 4
}

/// The previewing thread's own.
struct Previewer {
    control: Arc<Control>,
    name: String,
    /// The file opened, and its decoder, while spots are asked for.
    work: Option<Work>,
    /// The stream that couldn't be opened, not tried again.
    failed: Option<usize>,
}

/// The file opened again, with a decoder for one of its video streams.
struct Work {
    input: Input,
    stream: usize,
    time_base: f64,
    decoder: VideoDecoder,
    /// Takes the decoder's frames.
    shared: Arc<Shared>,
    /// Decoding may go on from the frame shown last without seeking: it
    /// was decoded to, and nothing's been sent to the decoder since.
    goes_on: bool,
}

impl Previewer {
    fn new(control: Arc<Control>) -> Self {
        Self {
            name: control.source.name(),
            control,
            work: None,
            failed: None,
        }
    }

    fn run(mut self) {
        while let Some((ask, changes)) = self.next() {
            if self.cached(ask, changes) {
                continue;
            }
            if self.failed == Some(ask.stream) || self.open(ask.stream).is_err() {
                self.failed = Some(ask.stream);
                self.control.show(changes, Previewed::Nothing, None);
                continue;
            }
            let work = self.work.as_mut().expect("opened for it");
            work.preview(ask, changes, &self.control, &self.name);
        }
        self.work = None;
        self.control.open.store(false, Ordering::Relaxed);
        #[cfg(test)]
        crate::testing::changed();
    }

    /// The spot to show next, with its count: none once it stops, or
    /// nothing's been asked for a while. Its decoder is let go of once
    /// nothing's been asked for a little while.
    fn next(&mut self) -> Option<(Ask, u64)> {
        let control = self.control.clone();
        loop {
            {
                let mut state = control.state.lock();
                loop {
                    if control.stopped() {
                        state.running = false;
                        return None;
                    }
                    if let Some(ask) = state.asked
                        && !state.answered()
                    {
                        return Some((ask, state.changes));
                    }
                    let idle = control.time.now().saturating_duration_since(state.last);
                    if idle >= control.idle.pictures {
                        // Kept till it's let go of where it looks in the
                        // cache: the file's pictures, while it's open.
                        if control.cache.is_none() {
                            state.kept.clear();
                        }
                        state.result = None;
                        state.asked = None;
                        state.running = false;
                        return None;
                    }
                    if self.work.is_some() && idle >= control.idle.decoder {
                        break;
                    }
                    let until = if self.work.is_some() {
                        control.idle.decoder
                    } else {
                        control.idle.pictures
                    };
                    control.changed.wait_for(&mut state, until - idle);
                }
            }
            // Let go of outside the lock, as closing a decoder takes a while.
            self.work = None;
            control.open.store(false, Ordering::Relaxed);
            #[cfg(test)]
            crate::testing::changed();
        }
    }

    /// Show the spot `ask` counted `changes` from the frame the file's
    /// players keep there, if one's kept: whether it showed.
    fn cached(&mut self, ask: Ask, changes: u64) -> bool {
        let Some(cache) = self.control.cache.as_ref().and_then(|place| place.cache()) else {
            return false;
        };
        let time = ask.end.map_or(ask.time, |end| ask.time.min(end)).max(0.0);
        let Some((found, till)) = cache.peek(ask.pick, time) else {
            return false;
        };
        let Some(image) = (image_within(&found.picture, LONG_SIDE))
            .inspect_err(|err| log::debug!("previewing from the cache: {err:#}"))
            .ok()
        else {
            return false;
        };
        #[cfg(test)]
        self.control.cached.fetch_add(1, Ordering::Relaxed);
        let thumbnail = Thumbnail {
            image,
            time: found.pts,
        };
        let kept = Some((ask.stream, till - found.pts));
        self.control
            .show(changes, Previewed::Exact(thumbnail), kept);
        // Whatever it decoded, it has to seek from now.
        if let Some(work) = &mut self.work {
            work.goes_on = false;
        }
        true
    }

    /// Open the file and a decoder for video stream `stream`, unless
    /// they're open.
    fn open(&mut self, stream: usize) -> Result<()> {
        if self.work.as_ref().is_some_and(|w| w.stream == stream) {
            return Ok(());
        }
        self.work = None;
        let control = self.control.clone();
        let options = control.options;
        let stopping = control.clone();
        let input = open_input(&control.source, options.max_short_side, move || {
            stopping.stopped()
        })?;
        let streams: Vec<StreamInfo> = input.streams().map(|s| StreamInfo::of(&s)).collect();
        let Some(info) = streams.get(stream) else {
            bail!("no stream {stream}");
        };
        let decoder = VideoDecoder::on(
            info,
            options.max_short_side,
            options.hardware,
            Threading::One,
            &Time::System,
        )?
        .within(LONG_SIDE);
        let shared = Arc::new(Shared::new(None, 1.0));
        shared.reset_queues(shared.serial());
        self.work = Some(Work {
            time_base: f64::from(info.time_base),
            stream,
            input,
            decoder,
            shared,
            goes_on: false,
        });
        control.open.store(true, Ordering::Relaxed);
        #[cfg(test)]
        crate::testing::changed();
        Ok(())
    }
}

impl Work {
    /// Show the frame at the spot `ask`, counted `changes`, or that it
    /// won't, unless another's asked for meanwhile: one a little ahead is
    /// decoded on to, the frames between not made into pictures.
    fn preview(&mut self, ask: Ask, mut changes: u64, control: &Control, name: &str) {
        let mut target = self.clamped(ask);
        let shared = self.shared.clone();
        let mut session = Session {
            shared: &shared,
            name,
            serial: shared.serial(),
            seek_target: Some(target),
            settled: true,
            scrub: true,
            start_offset: Some(ask.start),
            captions_wait: false,
            leads: false,
            converts_apart: false,
        };
        if self.goes_on_to(target) {
            self.decoder.retarget();
        } else if !self.start(ask, target, changes, control, &mut session) {
            return;
        }
        self.goes_on = false;
        loop {
            if let Some(frame) = self.take() {
                self.goes_on = self.shown(&frame, target, changes, control);
                return;
            }
            match control.changed(changes) {
                None => {}
                Some(Some((next, now)))
                    if (next.stream, next.start) == (ask.stream, ask.start)
                        && self.clamped(next) >= target
                        && self.decoder.reaches(self.clamped(next), Some(target)) =>
                {
                    // Ahead of where it's going: it goes on there.
                    target = self.clamped(next);
                    changes = now;
                    session.seek_target = Some(target);
                }
                Some(_) => return,
            }
            let Some(packet) = self.next_packet() else {
                self.decoder.finish(&session);
                match self.take() {
                    Some(frame) => {
                        self.shown(&frame, target, changes, control);
                    }
                    None => control.show(changes, Previewed::Nothing, None),
                }
                return;
            };
            let read = packet_time(&packet, self.time_base).map(|time| time - ask.start);
            #[cfg(test)]
            if let Some(read) = read {
                let mut furthest = control.furthest.lock();
                *furthest = furthest.max(read);
            }
            if read.is_some_and(|read| read > target + MISSING_REACH) {
                control.show(changes, Previewed::Nothing, None);
                return;
            }
            #[cfg(test)]
            control.take_slowed();
            let _room = pool::global().admit();
            self.decoder.decode(&packet, &session);
        }
    }

    /// Seek to the keyframe before `target`, the spot `ask` counted
    /// `changes` as clamped, and give the decoder its packet: its picture
    /// shown first where the spot is far past it. Whether it got there:
    /// else it's shown nothing will show, unless another spot's asked for.
    fn start(
        &mut self,
        ask: Ask,
        target: f64,
        changes: u64,
        control: &Control,
        session: &mut Session,
    ) -> bool {
        self.reset();
        let at = prefetch::target(target, ask.start);
        #[cfg(test)]
        control.seeks.fetch_add(1, Ordering::Relaxed);
        if let Err(err) = self.input.seek(at, ..at) {
            log::debug!("{}: previewing {target:.2}s: {err}", session.name);
            control.show(changes, Previewed::Nothing, None);
            return false;
        }
        let key = loop {
            if control.changed(changes).is_some() {
                return false;
            }
            match self.next_packet() {
                Some(packet) if packet.is_key() => break packet,
                Some(_) => {}
                None => {
                    control.show(changes, Previewed::Nothing, None);
                    return false;
                }
            }
        };
        let key_time = packet_time(&key, self.time_base).map(|time| time - ask.start);
        if key_time.is_some_and(|key| target - key >= KEYFRAME_FIRST) {
            // The keyframe alone, taken out at once.
            session.seek_target = None;
            let _room = pool::global().admit();
            self.decoder.decode(&key, session);
            self.decoder.finish(session);
            if let Some(frame) = self.take()
                && let Some(thumbnail) = thumbnail_of(&frame)
            {
                control.show(changes, Previewed::Near(thumbnail), None);
            }
            self.reset();
            session.seek_target = Some(target);
        }
        let _room = pool::global().admit();
        self.decoder.decode(&key, session);
        true
    }

    /// Show `frame`, decoded for the spot `target` counted `changes`: its
    /// picture, where it's the frame there or the one after it, a frame
    /// missing, and kept; else nothing. Whether it showed.
    fn shown(&self, frame: &VideoFrame, target: f64, changes: u64, control: &Control) -> bool {
        let duration = self.decoder.frame_duration;
        let near = frame.pts <= target + duration;
        let thumbnail = near.then(|| thumbnail_of(frame)).flatten();
        let shown = thumbnail.is_some();
        match thumbnail {
            Some(thumbnail) => control.show(
                changes,
                Previewed::Exact(thumbnail),
                Some((self.stream, duration)),
            ),
            None => control.show(changes, Previewed::Nothing, None),
        }
        shown
    }

    /// Whether decoding goes on to `target` from the frame shown last,
    /// without seeking: it's past that frame, and not far.
    fn goes_on_to(&self, target: f64) -> bool {
        let duration = self.decoder.frame_duration;
        self.goes_on
            && (self.decoder.position()).is_some_and(|shown| target >= shown + duration)
            && self.decoder.reaches(target, None)
    }

    /// Where the frame at `ask` is looked for: no further on than half a
    /// frame before the media ends, where the last frame shows.
    fn clamped(&self, ask: Ask) -> f64 {
        let last = ask.end.map(|end| end - self.decoder.frame_duration / 2.0);
        last.map_or(ask.time, |last| ask.time.min(last)).max(0.0)
    }

    /// Start decoding afresh, letting go of what's queued.
    fn reset(&mut self) {
        self.decoder.reset();
        self.goes_on = false;
        self.shared.reset_queues(self.shared.serial());
    }

    /// The next frame decoded, if one's come out.
    fn take(&self) -> Option<VideoFrame> {
        self.shared.frames()?.pop_front()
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
}

/// `frame`'s picture in memory, as it shows on an SDR screen, its HDR
/// tone mapped as its block says; none where it can't be read.
fn thumbnail_of(frame: &VideoFrame) -> Option<Thumbnail> {
    let image = image_of(&frame.picture)
        .inspect_err(|err| log::debug!("previewing: {err:#}"))
        .ok()?;
    Some(Thumbnail {
        image,
        time: frame.pts,
    })
}

/// `picture` as `image_of` has it, at most `long` pixels across its longer
/// side: a frame on the GPU read back and scaled down as it's converted,
/// a picture in memory scaled down.
pub(super) fn image_within(picture: &Picture, long: u32) -> Result<Arc<RenderImage>> {
    let (width, height) = picture.size();
    let longer = width.max(height);
    if longer <= long {
        return match picture {
            Picture::Image(image) => Ok(image.clone()),
            Picture::Frame(_) => image_of(picture),
        };
    }
    let fit =
        |side: u32| ((u64::from(side) * u64::from(long)).div_ceil(u64::from(longer)) as u32).max(2);
    let (to_width, to_height) = (fit(width), fit(height));
    let (width, height, bgra) = match picture {
        Picture::Image(image) => {
            let bgra = image.as_bytes(0).context("the picture has no pixels")?;
            let buffer = image::RgbaImage::from_raw(width, height, bgra.to_vec())
                .context("the picture has the wrong size")?;
            let small = image::imageops::thumbnail(&buffer, to_width, to_height);
            (to_width, to_height, small.into_raw())
        }
        Picture::Frame(frame) => match still::read_back(frame)? {
            Some(read) => convert_pixels(&mut None, Some(to_width.min(to_height)), &read)?,
            None => return image_of(picture),
        },
    };
    let buffer = image::RgbaImage::from_raw(width, height, bgra)
        .context("the picture has the wrong size")?;
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

/// `picture` as BGRA in memory, for gpui to draw.
fn image_of(picture: &Picture) -> Result<Arc<RenderImage>> {
    let still = still::shown(picture, false)?;
    // Back to 8 bits from the 16 they were widened to, rounded.
    let byte = |sample: u16| ((u32::from(sample) + 128) / 257) as u8;
    let mut bgra = Vec::with_capacity(still.pixels.len() * 4);
    for (index, &[red, green, blue]) in still.pixels.iter().enumerate() {
        let alpha = (still.alpha.as_ref()).map_or(u8::MAX, |alpha| byte(alpha[index]));
        bgra.extend_from_slice(&[byte(blue), byte(green), byte(red), alpha]);
    }
    let buffer = image::RgbaImage::from_raw(still.width, still.height, bgra)
        .context("the picture has the wrong size")?;
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

#[cfg(test)]
#[path = "tests/preview.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/preview_samples.rs"]
mod samples;
