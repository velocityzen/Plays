//! Small pictures of the video for the position of the pointer on the seek
//! bar.
//!
//! A separate thread opens the file again and decodes it with its own decoder.
//! It works on the latest requested position. If the keyframe is far before the
//! position, the picture of the keyframe shows first.
//!
//! A pointer that moves asks for another position every few milliseconds,
//! before the frame at the last one is ready. Pictures are therefore also made
//! of frames on the way, if they are nearer to the pointer than the finished
//! ones. Until the frame at a position is decoded, the nearest finished picture
//! shows.
//! Decoding goes on from where it stopped if the new position is ahead and has
//! the same keyframe.
//!
//! Finished pictures are kept, so that a position shows immediately the next
//! time. The decoder closes 3 seconds after the last request. The pictures are
//! freed and the thread ends 60 seconds after it.
//!
//! Use previews only for local files, because a stream must not be read twice.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use ffmpeg::format::context::Input;
use ffmpeg_next as ffmpeg;
use gpui::RenderImage;
use parking_lot::{Condvar, Mutex};
use threads::{Ended, Runs};

use super::convert_pixels;
use super::demux::{next_packet_of, packet_time};
use super::hooks::{PreviewHooked, PreviewHooks as _, changed};
use super::prefetch;
use super::video::{Threading, VideoDecoder};
use super::{DecodeOptions, Session, Shared, StreamInfo, VideoFrame, open_input};
use crate::clock::{Time, Wake};
use crate::filtering::SharedFilters;
use crate::frame_cache::Place;
use crate::picture::{Look, Picture, Tone};
use crate::source::Source;
use crate::still;

/// The longer side of a preview picture is at most this long, in pixels.
pub const LONG_SIDE: u32 = 384;
/// How far past a spot it reads for the frame there, in seconds, before
/// taking it as one that won't decode.
const MISSING_REACH: f64 = 1.0;
/// Decoding this many frames takes about as long as going to a keyframe and
/// making a picture of it: a spot no further on is decoded to at once.
const CLOSE_FRAMES: f64 = 8.0;
/// How many packets are decoded from one picture on the way to a spot to the
/// next at least: making each takes as long as decoding one or two.
const PICTURE_EVERY: usize = 4;
/// How far from a spot a picture made for another one can be for that spot,
/// as a share of the media's length: 50 points along a bar of a thousand.
/// Further off it's `Previewed::Far`.
const NEAR_SHARE: f64 = 0.05;
/// How much of the pictures it keeps, in bytes.
const KEPT_BYTES: usize = 32 << 20;
/// How long after the last spot asked for it lets go of its decoder, then
/// of its pictures and thread.
const IDLE: Idle = Idle {
    decoder: Duration::from_secs(3),
    pictures: Duration::from_secs(60),
};

/// How long after the last spot asked for it lets go of its decoder, then
/// of its pictures and thread.
#[derive(Clone, Copy, Debug)]
struct Idle {
    decoder: Duration,
    pictures: Duration,
}

/// A small picture of a frame.
#[derive(Clone, Debug)]
pub struct Thumbnail {
    /// The picture.
    pub image: Arc<RenderImage>,
    /// The media time of the frame, in seconds.
    pub time: f64,
}

/// The picture that is available for a position.
#[derive(Clone, Debug)]
pub enum Previewed {
    /// There is no picture yet. Ask again later.
    Coming,
    /// The nearest picture that is ready: of the keyframe before the position,
    /// or of a position near it. The exact frame is not decoded yet.
    Near(Thumbnail),
    /// The nearest picture that is ready, but of a position far away. Show it
    /// only in place of another preview, so that the picture follows a pointer
    /// that moves fast. Ask again later.
    Far(Thumbnail),
    /// The frame at the position.
    Exact(Thumbnail),
    /// There is no picture for the position, because the video cannot be
    /// decoded there.
    Nothing,
}

/// The previews of a player. The thread stops when this value is dropped.
pub struct Preview {
    control: Arc<Control>,
}

/// The previews of one video stream. Create it with [`Preview::of`].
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
    idle: Idle,
    /// Where it reads the time, to tell how long nothing's been asked.
    time: Time,
    /// Where the file's players keep their frames, looked in first.
    cache: Option<Arc<Place>>,
    state: Mutex<State>,
    changed: Condvar,
    stop: AtomicBool,
    /// What a test slows in it and counts.
    hooks: PreviewHooked,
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

impl Ask {
    /// Whether the frame at `time` is near this spot.
    fn is_near(&self, time: f64) -> bool {
        (self.end).is_none_or(|end| (time - self.time).abs() <= end * NEAR_SHARE)
    }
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
    runs: Runs,
    /// Whether its thread's decoder is open.
    open: bool,
}

impl State {
    /// Whether what shows for the spot asked for is settled.
    fn answered(&self) -> bool {
        matches!(
            &self.result,
            Some((at, Previewed::Exact(_) | Previewed::Nothing)) if *at == self.changes
        )
    }

    /// What shows now for the spot asked for, `ask`, with `tone`: till
    /// that's settled, the nearest picture kept.
    fn showing(&self, ask: Ask, tone: Tone) -> Previewed {
        let own = (self.result.as_ref())
            .filter(|(at, _)| *at == self.changes)
            .map(|(_, previewed)| previewed);
        let keyframe = match own {
            Some(settled @ (Previewed::Exact(_) | Previewed::Nothing)) => return settled.clone(),
            Some(Previewed::Near(keyframe)) => Some(keyframe),
            Some(Previewed::Coming | Previewed::Far(_)) | None => None,
        };
        let nearest = match keyframe {
            Some(keyframe) => (self.kept).no_further(ask.stream, tone, ask.time, keyframe.time),
            None => self.kept.nearest(ask.stream, tone, ask.time),
        };
        match (nearest.or(keyframe).cloned(), keyframe) {
            (None, _) => Previewed::Coming,
            (Some(nearest), None) if !ask.is_near(nearest.time) => Previewed::Far(nearest),
            (Some(nearest), _) => Previewed::Near(nearest),
        }
    }
}

impl Wake for Control {
    /// Have its thread look again at how long nothing's been asked.
    fn wake(&self) {
        let _state = self.state.lock();
        self.changed.notify_all();
    }
}

impl Preview {
    /// Creates the previews for `source`. The thread starts with the first
    /// request.
    ///
    /// `options` says how to decode, and `time` measures how long nothing was
    /// requested. If `cache` is
    /// given, the previews first look for a frame in the frame cache of the
    /// file.
    pub fn new(
        source: Source,
        options: DecodeOptions,
        time: Time,
        cache: Option<Arc<Place>>,
    ) -> Self {
        Self::idling(source, options, IDLE, time, cache)
    }

    /// As `new`, letting go of what it holds after `idle`.
    fn idling(
        source: Source,
        options: DecodeOptions,
        idle: Idle,
        time: Time,
        cache: Option<Arc<Place>>,
    ) -> Self {
        let last = time.now();
        let control = Arc::new(Control {
            source,
            // Small, they show no more for being filtered.
            options: DecodeOptions {
                filters: SharedFilters::default(),
                ..options
            },
            idle,
            time,
            cache,
            state: Mutex::new(State {
                asked: None,
                changes: 0,
                last,
                result: None,
                kept: Kept::default(),
                runs: Runs::default(),
                open: false,
            }),
            changed: Condvar::new(),
            stop: AtomicBool::new(false),
            hooks: PreviewHooked::default(),
        });
        let waiting: Arc<dyn Wake> = control.clone();
        control.time.register_wake(Arc::downgrade(&waiting));
        Self { control }
    }

    /// Returns the previews of the video stream `stream`.
    ///
    /// `pick` is the number of the video track selection of the player.
    /// `start` is the time in the timestamps of the file where the media
    /// starts. `end` is the media time of the end, if it is known. Both are in
    /// seconds.
    pub fn of(&self, stream: usize, pick: u64, start: f64, end: Option<f64>) -> Previewing {
        Previewing {
            control: self.control.clone(),
            stream,
            pick,
            start,
            end,
        }
    }

    /// Returns whether the thread runs, and whether its decoder is open.
    #[cfg(debug_assertions)]
    pub fn activity(&self) -> (bool, bool) {
        let state = self.control.state.lock();
        (state.runs.any(), state.open)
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
    /// Requests the picture for the media time `time`, and returns what is
    /// available now.
    ///
    /// The request replaces the one before. Call this again with the same time
    /// until the result is [`Previewed::Exact`] or [`Previewed::Nothing`].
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
        let tone = control.options.tone.get();
        let mut state = control.state.lock();
        state.last = now;
        if state.asked != Some(ask) {
            state.asked = Some(ask);
            state.changes += 1;
            let changes = state.changes;
            state.result = (state.kept.find(ask.stream, tone, time))
                .map(|kept| (changes, Previewed::Exact(kept)));
            control.changed.notify_all();
        }
        if !state.runs.any() && !state.answered() {
            control.start(&mut state);
        }
        state.showing(ask, tone)
    }
}

impl Control {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Start its thread, for the spot asked for: nothing shows for it if
    /// the thread doesn't start.
    fn start(self: &Arc<Self>, state: &mut State) {
        let (control, after) = (self.clone(), self.clone());
        let name = ::decoders::thread_name("preview", &self.source.name());
        let work = move || {
            Previewer::new(control).run();
        };
        if let Err(err) = (state.runs).start(name, work, move |ended| after.ended(ended)) {
            log::warn!("couldn't start previewing: {err}");
            state.result = Some((state.changes, Previewed::Nothing));
        }
    }

    /// Its thread is over, and its decoder closed. Another is started for
    /// a spot asked for since it last looked for one; nothing shows for
    /// one it panicked over.
    fn ended(self: &Arc<Self>, ended: Ended<()>) {
        self.hooks.ending();
        let mut state = self.state.lock();
        state.runs.end(&ended);
        state.open = false;
        if let Err(said) = ended.how() {
            log::error!("{}: previewing stopped: {said}", self.source.name());
            state.result = Some((state.changes, Previewed::Nothing));
        } else if !self.stopped() && state.asked.is_some() && !state.answered() {
            self.start(&mut state);
        }
        drop(state);
        changed();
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

    /// Whether a picture of the frame at `time` would be nearer to the spot
    /// `ask` than those kept.
    fn lacks(&self, ask: Ask, time: f64) -> bool {
        let tone = self.options.tone.get();
        let state = self.state.lock();
        (state.kept.no_further(ask.stream, tone, ask.time, time)).is_none()
    }

    /// Have the nearest picture kept show for the spot `ask`, counted
    /// `changes`, till its own is made, however far off: whether it does,
    /// being no further off than the spot's keyframe, at `key`.
    fn stands_in(&self, ask: Ask, changes: u64, key: f64) -> bool {
        let tone = self.options.tone.get();
        let mut state = self.state.lock();
        let nearest = state.kept.no_further(ask.stream, tone, ask.time, key);
        let Some(nearest) = nearest.cloned() else {
            return false;
        };
        if state.changes == changes {
            state.result = Some((changes, Previewed::Near(nearest)));
        }
        changed();
        true
    }

    /// Show `previewed` for the spot counted `changes`, if it's still the
    /// one asked for. A frame's picture is kept either way, as made for
    /// video stream `stream`, a frame `duration` long, to show near where
    /// the pointer is by now.
    fn show(&self, changes: u64, previewed: Previewed, kept: Option<(usize, f64)>) {
        let tone = self.options.tone.get();
        let mut state = self.state.lock();
        if let (
            Previewed::Exact(thumbnail) | Previewed::Near(thumbnail),
            Some((stream, duration)),
        ) = (&previewed, kept)
        {
            state.kept.keep(stream, tone, duration, thumbnail.clone());
        }
        if state.changes == changes {
            self.hooks.shown(changes, &previewed);
            state.result = Some((changes, previewed));
        }
        changed();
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

    /// The picture kept of the frame nearest to `time` in video stream
    /// `stream`, as made with `tone`.
    fn nearest(&self, stream: usize, tone: Tone, time: f64) -> Option<&Thumbnail> {
        let off = |thumbnail: &Thumbnail| (thumbnail.time - time).abs();
        (self.pictures.iter())
            .filter(|kept| kept.stream == stream && kept.tone == tone)
            .map(|kept| &kept.thumbnail)
            .min_by(|a, b| off(a).total_cmp(&off(b)))
    }

    /// As `nearest`, if it's no further from `time` than `other` is.
    fn no_further(&self, stream: usize, tone: Tone, time: f64, other: f64) -> Option<&Thumbnail> {
        (self.nearest(stream, tone, time))
            .filter(|kept| (kept.time - time).abs() <= (other - time).abs())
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
    /// What the decoder was given since it was last reset, the file read
    /// up to there: none where decoding can't go on from it.
    run: Option<Run>,
}

/// The packets a decoder was given, from a keyframe on.
#[derive(Clone, Copy, Debug)]
struct Run {
    /// The keyframe's time, if its packet says it.
    key: Option<f64>,
    /// How many of the stream's packets, the keyframe's too.
    given: usize,
    /// How many of them it had been given at its last picture, if it made
    /// one: the keyframe's, or a nearer one kept, counts.
    pictured: Option<usize>,
    /// The spot it was going to last: not every frame before it is
    /// decoded.
    target: f64,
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
            self.let_go();
        }
    }

    /// Let go of its decoder, if it has one, outside the state's lock, as
    /// closing one takes a while.
    fn let_go(&mut self) {
        self.work = None;
        self.control.state.lock().open = false;
        changed();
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
        let Some(image) =
            (image_within(&found.picture, LONG_SIDE, self.control.options.tone.look()))
                .inspect_err(|err| log::debug!("previewing from the cache: {err:#}"))
                .ok()
        else {
            return false;
        };
        self.control.hooks.cached();
        let thumbnail = Thumbnail {
            image,
            time: found.pts,
        };
        let kept = Some((ask.stream, till - found.pts));
        self.control
            .show(changes, Previewed::Exact(thumbnail), kept);
        true
    }

    /// Open the file and a decoder for video stream `stream`, unless
    /// they're open.
    fn open(&mut self, stream: usize) -> Result<()> {
        if self.work.as_ref().is_some_and(|w| w.stream == stream) {
            return Ok(());
        }
        self.let_go();
        let control = self.control.clone();
        let options = &control.options;
        let stopping = control.clone();
        let input = open_input(
            &control.source,
            &options.certificates,
            options.max_short_side,
            move || stopping.stopped(),
        )?;
        let streams: Vec<StreamInfo> = input.streams().map(|s| StreamInfo::of(&s)).collect();
        let Some(info) = streams.get(stream) else {
            bail!("no stream {stream}");
        };
        let decoder =
            VideoDecoder::on(info, options, Threading::One, &Time::System)?.within(LONG_SIDE);
        let shared = Arc::new(Shared::new(None, 1.0));
        shared.reset_queues(shared.serial());
        self.work = Some(Work {
            time_base: f64::from(info.time_base),
            stream,
            input,
            decoder,
            shared,
            run: None,
        });
        control.state.lock().open = true;
        changed();
        Ok(())
    }
}

impl Work {
    /// Show the frame at the spot `ask`, counted `changes`, or that it
    /// won't. Another spot asked for meanwhile ends it, a picture of a
    /// frame on the way made first where one's due: a pointer that keeps
    /// moving would never show one else.
    fn preview(&mut self, ask: Ask, changes: u64, control: &Control, name: &str) {
        let target = self.clamped(ask);
        let shared = self.shared.clone();
        let mut session = Session {
            shared: &shared,
            name,
            serial: shared.serial(),
            seek_target: Some(target),
            seek_frame: None,
            settled: true,
            scrub: true,
            live: false,
            start_offset: Some(ask.start),
            captions_wait: false,
            leads: false,
            converts_apart: false,
        };
        if !self.goes_on_to(target) && !self.start(ask, target, changes, control, &mut session) {
            return;
        }
        if let Some(run) = &mut self.run {
            run.target = target;
        }
        self.decoder.retarget();
        // Whether it got any further.
        let mut further = false;
        loop {
            if let Some(frame) = self.take() {
                if let Some(run) = &mut self.run {
                    run.pictured = Some(run.given);
                }
                if session.seek_target.is_none() {
                    self.passed(&frame, changes, control);
                } else if !self.shown(&frame, target, changes, control) {
                    self.run = None;
                }
                return;
            }
            match control.changed(changes) {
                Some(None) => return,
                Some(Some((next, _))) if further && session.seek_target.is_some() => {
                    if !self.is_due(next, control) {
                        return;
                    }
                    // The next frame out, whichever it is.
                    session.seek_target = None;
                }
                _ => {}
            }
            let Some(packet) = next_packet_of(&mut self.input, self.stream) else {
                self.run = None;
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
            control.hooks.read(read);
            if read.is_some_and(|read| read > target + MISSING_REACH) {
                self.run = None;
                control.show(changes, Previewed::Nothing, None);
                return;
            }
            control.hooks.decoding(&control.time);
            let _room = self.decoder.admit();
            self.decoder.decode(&packet, &session);
            if let Some(run) = &mut self.run {
                run.given += 1;
            }
            further = true;
        }
    }

    /// Seek to the keyframe before `target`, the spot `ask` counted
    /// `changes` as clamped, and have the decoder decode from there: on
    /// from its run, where that started at the same keyframe, else from
    /// the keyframe's packet, its picture shown first where the spot is
    /// far past it and no nearer one is kept. Whether it got there: else
    /// it's shown nothing will show, or another spot's asked for.
    fn start(
        &mut self,
        ask: Ask,
        target: f64,
        changes: u64,
        control: &Control,
        session: &mut Session,
    ) -> bool {
        // The file's read from elsewhere from now.
        let run = self.run.take();
        let at = prefetch::target(target, ask.start);
        if let Err(err) = self.input.seek(at, ..at) {
            log::debug!("{}: previewing {target:.2}s: {err}", session.name);
            control.show(changes, Previewed::Nothing, None);
            return false;
        }
        let time_base = self.time_base;
        let time_of = |packet: &_| packet_time(packet, time_base).map(|time| time - ask.start);
        let key = loop {
            match next_packet_of(&mut self.input, self.stream) {
                Some(packet) if packet.is_key() => break packet,
                // None before the spot: another asked for goes first.
                Some(packet)
                    if time_of(&packet).is_none_or(|time| time > target)
                        && control.changed(changes).is_some() =>
                {
                    return false;
                }
                Some(_) if control.stopped() => return false,
                Some(_) => {}
                None => {
                    control.show(changes, Previewed::Nothing, None);
                    return false;
                }
            }
        };
        let key_time = time_of(&key);
        let far = key_time.filter(|_| !self.is_close(key_time, target));
        let first = far.is_some_and(|key| !control.stands_in(ask, changes, key));
        if let Some(run) = run
            && run.key.is_some()
            && run.key == key_time
            && self.leads_to(run, target)
        {
            for _ in 1..run.given {
                if next_packet_of(&mut self.input, self.stream).is_none() {
                    break;
                }
            }
            self.run = Some(run);
            return true;
        }
        control.hooks.starting();
        self.reset();
        let mut pictured = far.filter(|_| !first).map(|_| 1);
        if first {
            // The keyframe alone, taken out at once.
            session.seek_target = None;
            let room = self.decoder.admit();
            self.decoder.decode(&key, session);
            self.decoder.finish(session);
            drop(room);
            if let Some(frame) = self.take()
                && let Some(thumbnail) = thumbnail_of(&frame, self.decoder.look())
            {
                let kept = Some((self.stream, self.decoder.frame_duration));
                control.show(changes, Previewed::Near(thumbnail), kept);
                pictured = Some(1);
            }
            self.reset();
            session.seek_target = Some(target);
            if pictured.is_some() && control.changed(changes).is_some() {
                return false;
            }
        }
        let _room = self.decoder.admit();
        self.decoder.decode(&key, session);
        self.run = Some(Run {
            key: key_time,
            given: 1,
            pictured,
            target,
        });
        true
    }

    /// Keep the picture of `frame`, on the way to the spot counted
    /// `changes`, to show near where the pointer is by now.
    fn passed(&self, frame: &VideoFrame, changes: u64, control: &Control) {
        if let Some(thumbnail) = thumbnail_of(frame, self.decoder.look()) {
            let kept = Some((self.stream, self.decoder.frame_duration));
            control.show(changes, Previewed::Near(thumbnail), kept);
        }
    }

    /// Show `frame`, decoded for the spot `target` counted `changes`: its
    /// picture, where it's the frame there or the one after it, a frame
    /// missing, and kept; else nothing. Whether it showed.
    fn shown(&self, frame: &VideoFrame, target: f64, changes: u64, control: &Control) -> bool {
        let duration = self.decoder.frame_duration;
        let near = frame.pts <= target + duration;
        let thumbnail = near
            .then(|| thumbnail_of(frame, self.decoder.look()))
            .flatten();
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

    /// Whether decoding goes on to `target` from its run without looking
    /// for a nearer keyframe: it's just ahead.
    fn goes_on_to(&self, target: f64) -> bool {
        self.run.is_some_and(|run| {
            self.leads_to(run, target) && self.is_close(self.decoder.position().or(run.key), target)
        })
    }

    /// Whether the next frame out is to be made into a picture, for the
    /// pointer at `next` by now: a few came out since the last one, and
    /// it's nearer than those kept.
    fn is_due(&self, next: Ask, control: &Control) -> bool {
        self.run.is_some_and(|run| {
            let since = run.pictured.map(|at| run.given - at);
            since.is_none_or(|since| since >= PICTURE_EVERY)
                && (self.decoder.position().or(run.key)).is_none_or(|at| control.lacks(next, at))
        })
    }

    /// Whether `target` is so few frames past `from`, if that's known, that
    /// it's decoded to at once.
    fn is_close(&self, from: Option<f64>, target: f64) -> bool {
        from.is_some_and(|from| target - from < CLOSE_FRAMES * self.decoder.frame_duration)
    }

    /// Whether the frame at `target` is still to come out of the decoder
    /// after `run`: it's past the frame out last, and past where the run
    /// was going, as not every frame before that is decoded.
    fn leads_to(&self, run: Run, target: f64) -> bool {
        let duration = self.decoder.frame_duration;
        target >= run.target
            && (self.decoder.position()).is_none_or(|shown| target >= shown + duration)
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
        self.run = None;
        self.shared.reset_queues(self.shared.serial());
    }

    /// The next frame decoded, if one's come out.
    fn take(&self) -> Option<VideoFrame> {
        self.shared.frames()?.pop_front()
    }
}

/// `frame`'s picture in memory, as it shows on an SDR screen, its HDR
/// tone mapped as `look` says; none where it can't be read.
fn thumbnail_of(frame: &VideoFrame, look: Look) -> Option<Thumbnail> {
    let image = image_of(&frame.picture, look)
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
pub(super) fn image_within(picture: &Picture, long: u32, look: Look) -> Result<Arc<RenderImage>> {
    let (width, height) = picture.size();
    let longer = width.max(height);
    if longer <= long {
        return match picture {
            Picture::Image(image) => Ok(image.clone()),
            Picture::Frame(_) => image_of(picture, look),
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
            Some(read) => convert_pixels(&mut None, Some(to_width.min(to_height)), &read, look)?,
            None => return image_of(picture, look),
        },
    };
    let buffer = image::RgbaImage::from_raw(width, height, bgra)
        .context("the picture has the wrong size")?;
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

/// `picture` as BGRA in memory, for gpui to draw, converted as `look` says.
fn image_of(picture: &Picture, look: Look) -> Result<Arc<RenderImage>> {
    let still = still::shown(picture, look, false)?;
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

#[cfg(any(test, feature = "testing"))]
#[path = "tests/preview_hooks.rs"]
pub mod hooks;

#[cfg(test)]
#[path = "tests/preview.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/preview_properties.rs"]
mod properties;

#[cfg(test)]
#[path = "tests/preview_samples.rs"]
mod samples;
