//! Small pictures of the video for the position of the pointer on the seek
//! bar.
//!
//! A separate thread opens the file again and decodes it with its own decoder.
//! It works on the latest requested position. If the keyframe is far before the
//! position, the picture of the keyframe shows first. The player owns the
//! pictures: the thread sends each one that it makes.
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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use ffmpeg::format::context::Input;
use ffmpeg_next as ffmpeg;
use gpui::RenderImage;
use threads::Ended;

use super::convert_pixels;
use super::demux::{next_packet_of, packet_time};
use super::hooks::{PreviewHooked, PreviewHooks as _, changed};
use super::prefetch;
use super::video::{Threading, VideoDecoder};
use super::{DecodeOptions, Session, Shared, StreamInfo, VideoFrame, open_input};
use crate::clock::{Time, Wake};
use crate::filtering::SharedFilters;
use crate::frame_cache::FrameCache;
use crate::hdr::ColorFormat;
use crate::nudge::Nudge;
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
    /// The spot asked for last.
    spot: Option<Spot>,
    /// How many spots were asked for.
    changes: u64,
    kept: Kept,
    /// Where the file's players keep their frames, if it's to look there first.
    cache: Option<Weak<FrameCache>>,
    /// How many pictures its threads made that it took in.
    taken: u64,
    /// To the thread that runs, if one does.
    orders: Option<Arc<Orders>>,
    /// Whether that thread's decoder is open.
    open: bool,
    /// What its threads tell it by, one after another.
    tells: Sender<Told>,
    told: Receiver<Told>,
}

/// What a preview and its thread both go by, which doesn't change but for
/// `stop`.
struct Control {
    source: Source,
    options: DecodeOptions,
    idle: Idle,
    /// Where it reads the time, to tell how long nothing's been asked.
    time: Time,
    /// Nudged as the thread lets go of something, for the player to hear
    /// of it while nothing's asked.
    nudge: Nudge,
    stop: AtomicBool,
    /// What a test slows in it and counts.
    hooks: PreviewHooked,
}

impl Control {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// A spot to ask for: `time`, in the video stream `stream`, the player's
/// pick `pick` of it, read as `colors`, of media that `start`s there on its
/// streams' timeline and `end`s, if that's known. All in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ask {
    pub time: f64,
    pub stream: usize,
    pub pick: u64,
    pub colors: Option<ColorFormat>,
    pub start: f64,
    pub end: Option<f64>,
}

impl Ask {
    /// Whether the frame at `time` is near this spot.
    fn is_near(&self, time: f64) -> bool {
        (self.end).is_none_or(|end| (time - self.time).abs() <= end * NEAR_SHARE)
    }
}

/// The spot asked for.
struct Spot {
    ask: Ask,
    /// Which of those asked for it is, from 1.
    number: u64,
    /// What its thread made for it, or what was kept.
    shows: Option<Previewed>,
}

impl Spot {
    /// Whether what shows for it is settled.
    fn is_settled(&self) -> bool {
        matches!(self.shows, Some(Previewed::Exact(_) | Previewed::Nothing))
    }
}

/// What the previewing thread is told.
enum Order {
    Show(Asked),
    /// Where the file's players keep their frames from now on.
    LookIn(Weak<FrameCache>),
    /// Its time moved on, as a test has it: it looks at it again.
    Look,
}

/// Tells the previewing thread, which stops once this is let go of.
struct Orders(Sender<Order>);

impl Wake for Orders {
    /// Have the thread look again at how long nothing's been asked.
    fn wake(&self) {
        let _ = self.0.send(Order::Look);
    }
}

/// A spot as its thread is asked for it, each time it is, the same or
/// another.
#[derive(Clone, Copy)]
struct Asked {
    ask: Ask,
    /// The spot's number.
    number: u64,
    /// When it was asked for.
    at: Instant,
    /// Whether what shows for it is settled: it's told so to know that it's
    /// still asked for things.
    settled: bool,
    /// The time of the nearest picture kept, of the first `taken` that were
    /// made.
    nearest: Option<f64>,
    taken: u64,
}

/// What the previewing thread tells.
enum Told {
    /// Its decoder is open, or no more.
    Open(bool),
    /// `previewed` shows for the spot `number`, if it's still the one asked
    /// for. A frame's picture is kept either way, as `made` says, to show
    /// near where the pointer is by now.
    Shows {
        number: u64,
        previewed: Previewed,
        made: Option<Made>,
    },
    /// The nearest picture kept shows for the spot `number` till its own is
    /// made, however far off, as it's no further off than the spot's
    /// keyframe, at `key`.
    StandsIn { number: u64, key: f64 },
    /// It's over, and its decoder closed.
    Ended(Ended<Over>),
}

/// How a picture was made: of a frame `duration` long of the video stream
/// `stream`, read as `colors`, with `tone`.
#[derive(Clone, Copy)]
struct Made {
    stream: usize,
    colors: Option<ColorFormat>,
    tone: Tone,
    duration: f64,
}

/// What a frame is of: a video stream, by its number, read as those colors,
/// and how long it is.
type Of = (usize, Option<ColorFormat>, f64);

/// Why the previewing thread is over.
enum Over {
    /// It was let go of.
    Stopped,
    /// Nothing was asked for a while, after the spot `last`.
    Idle { last: u64 },
}

impl Preview {
    /// Creates the previews for `source`. The thread starts with the first
    /// request.
    ///
    /// `options` says how to decode, and `time` measures how long nothing was
    /// requested. If `cache` is given, the previews first look for a frame in
    /// the frame cache of the file. The thread sends a signal to `nudge` when
    /// there is something to [`hear`](Self::hear) without a request.
    pub(crate) fn new(
        source: Source,
        options: DecodeOptions,
        time: Time,
        cache: Option<&Arc<FrameCache>>,
        nudge: Nudge,
    ) -> Self {
        Self::idling(source, options, (IDLE, time), cache, nudge)
    }

    /// As `new`, letting go of what it holds after `idle` of `time`.
    fn idling(
        source: Source,
        options: DecodeOptions,
        (idle, time): (Idle, Time),
        cache: Option<&Arc<FrameCache>>,
        nudge: Nudge,
    ) -> Self {
        let (tells, told) = mpsc::channel();
        let control = Arc::new(Control {
            source,
            // Small, they show no more for being filtered.
            options: DecodeOptions {
                filters: SharedFilters::default(),
                ..options
            },
            idle,
            time,
            nudge,
            stop: AtomicBool::new(false),
            hooks: PreviewHooked::default(),
        });
        Self {
            control,
            spot: None,
            changes: 0,
            kept: Kept::default(),
            cache: cache.map(Arc::downgrade),
            taken: 0,
            orders: None,
            open: false,
            tells,
            told,
        }
    }

    /// Asks for the picture of the spot `ask`, and returns what is available
    /// now.
    ///
    /// The request replaces the one before. Call this again with the same spot
    /// until the result is [`Previewed::Exact`] or [`Previewed::Nothing`].
    pub(crate) fn at(&mut self, ask: Ask) -> Previewed {
        self.hear();
        let tone = self.control.options.tone.get();
        if (self.spot.as_ref()).is_none_or(|spot| spot.ask != ask) {
            self.kept.read_as(ask.colors);
            self.changes += 1;
            let kept = self.kept.find(ask.stream, tone, ask.time);
            self.spot = Some(Spot {
                ask,
                number: self.changes,
                shows: kept.map(Previewed::Exact),
            });
        }
        self.order();
        (self.spot.as_ref()).map_or(Previewed::Nothing, |spot| self.showing(spot, tone))
    }

    /// Looks for frames in `cache` from now on, because the player joined it.
    /// This does nothing if the previews use no cache.
    pub(crate) fn look_in(&mut self, cache: &Arc<FrameCache>) {
        if let Some(looked_in) = &mut self.cache {
            *looked_in = Arc::downgrade(cache);
            if let Some(orders) = &self.orders {
                let _ = orders.0.send(Order::LookIn(looked_in.clone()));
            }
        }
    }

    /// Takes in what the thread made and did since the last call. Returns
    /// `true` if there was something.
    pub(crate) fn hear(&mut self) -> bool {
        let mut heard = false;
        while let Ok(told) = self.told.try_recv() {
            self.take(told);
            heard = true;
        }
        heard
    }

    /// Returns whether the thread runs, and whether its decoder is open.
    #[cfg(debug_assertions)]
    pub(crate) fn activity(&self) -> (bool, bool) {
        (self.orders.is_some(), self.open)
    }

    /// What shows now for `spot`, with `tone`: till that's settled, the
    /// nearest picture kept.
    fn showing(&self, spot: &Spot, tone: Tone) -> Previewed {
        let ask = spot.ask;
        let keyframe = match &spot.shows {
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

    /// Ask the thread for the spot, one started for it if none runs and it
    /// isn't settled.
    fn order(&mut self) {
        let Some(spot) = &self.spot else {
            return;
        };
        let ask = spot.ask;
        let tone = self.control.options.tone.get();
        let asked = Asked {
            ask,
            number: spot.number,
            at: self.control.time.now(),
            settled: spot.is_settled(),
            nearest: (self.kept.nearest(ask.stream, tone, ask.time)).map(|near| near.time),
            taken: self.taken,
        };
        match &self.orders {
            // One that just ended doesn't take it: it's asked for again once
            // that's heard (`ended`).
            Some(orders) => drop(orders.0.send(Order::Show(asked))),
            None if !asked.settled => self.start(asked),
            None => {}
        }
    }

    /// Start its thread, for the spot `asked` for: nothing shows for it if
    /// the thread doesn't start.
    fn start(&mut self, asked: Asked) {
        let (orders, receiver) = mpsc::channel();
        let orders = Arc::new(Orders(orders));
        let waiting: Arc<dyn Wake> = orders.clone();
        (self.control.time).register_wake(Arc::downgrade(&waiting));
        let line = Line {
            control: self.control.clone(),
            orders: receiver,
            tells: self.tells.clone(),
            cache: self.cache.clone(),
            asked,
            settled: None,
            made: asked.taken,
            under_way: VecDeque::new(),
        };
        let name = ::decoders::thread_name("preview", &self.control.source.name());
        let (control, tells) = (self.control.clone(), self.tells.clone());
        let ended = move |ended| {
            control.hooks.ending();
            let _ = tells.send(Told::Ended(ended));
            control.hooks.runs(false);
            control.nudge.nudge();
            changed();
        };
        self.control.hooks.runs(true);
        match threads::start(name, move || Previewer::new(line).run(), ended) {
            Ok(_) => self.orders = Some(orders),
            Err(err) => {
                log::warn!("couldn't start previewing: {err}");
                self.control.hooks.runs(false);
                self.settle_with_nothing();
            }
        }
    }

    /// Nothing shows for the spot asked for.
    fn settle_with_nothing(&mut self) {
        if let Some(spot) = &mut self.spot {
            spot.shows = Some(Previewed::Nothing);
        }
    }

    fn take(&mut self, told: Told) {
        match told {
            Told::Open(open) => self.open = open,
            Told::Shows {
                number,
                previewed,
                made,
            } => {
                if let (Previewed::Exact(picture) | Previewed::Near(picture), Some(made)) =
                    (&previewed, made)
                {
                    self.kept.keep(made, picture.clone());
                    self.taken += 1;
                }
                if let Some(spot) = (self.spot.as_mut()).filter(|spot| spot.number == number) {
                    self.control.hooks.shown(number, &previewed);
                    spot.shows = Some(previewed);
                }
            }
            Told::StandsIn { number, key } => {
                let tone = self.control.options.tone.get();
                if let Some(spot) = (self.spot.as_mut()).filter(|spot| spot.number == number) {
                    let Ask { stream, time, .. } = spot.ask;
                    let nearest = self.kept.no_further(stream, tone, time, key);
                    spot.shows = nearest.cloned().map(Previewed::Near);
                }
            }
            Told::Ended(ended) => self.ended(ended),
        }
    }

    /// Its thread is over. Another is started for a spot asked for since it
    /// last looked for one; nothing shows for one it panicked over.
    fn ended(&mut self, ended: Ended<Over>) {
        self.orders = None;
        self.open = false;
        match ended.how() {
            Err(said) => {
                let name = self.control.source.name();
                log::error!("{name}: previewing stopped: {said}");
                self.settle_with_nothing();
            }
            Ok(Over::Idle { last }) => {
                // Kept till it's let go of where it looks in the cache: the
                // file's pictures, while it's open.
                if self.cache.is_none() {
                    self.kept.clear();
                }
                self.spot.take_if(|spot| spot.number == last);
            }
            Ok(Over::Stopped) => {}
        }
        self.order();
    }
}

impl Drop for Preview {
    /// Its thread stops: it's told no more, too.
    fn drop(&mut self) {
        self.control.stop.store(true, Ordering::Relaxed);
    }
}

/// What the previewing thread is asked for, and tells.
struct Line {
    control: Arc<Control>,
    orders: Receiver<Order>,
    tells: Sender<Told>,
    /// Where the file's players keep their frames, looked in first.
    cache: Option<Weak<FrameCache>>,
    /// The spot asked for last.
    asked: Asked,
    /// The number of the spot it settled last.
    settled: Option<u64>,
    /// How many pictures were made, by the threads before it too.
    made: u64,
    /// Those that the spot was asked for without: their numbers, and how
    /// and at which time they were made, the oldest first.
    under_way: VecDeque<(u64, Made, f64)>,
}

/// What there is instead of the spot worked on.
enum Instead {
    Stopped,
    /// Another spot.
    Of(Asked),
}

impl Line {
    fn take(&mut self, order: Order) {
        let asked = match order {
            Order::Show(asked) => asked,
            Order::LookIn(cache) => {
                self.cache = Some(cache);
                return;
            }
            Order::Look => return,
        };
        self.asked = asked;
        while (self.under_way.front()).is_some_and(|(number, ..)| *number <= asked.taken) {
            self.under_way.pop_front();
        }
    }

    /// Take in what it was asked for by now.
    fn hear(&mut self) {
        while let Ok(order) = self.orders.try_recv() {
            self.take(order);
        }
    }

    /// Wait until it's asked for something, for at most `most`.
    fn wait(&mut self, most: Duration) {
        if let Ok(order) = self.orders.recv_timeout(most) {
            self.take(order);
        }
    }

    /// The spot asked for, if it's to be worked on.
    fn unsettled(&self) -> Option<Asked> {
        let settled = self.asked.settled || self.settled == Some(self.asked.number);
        (!settled).then_some(self.asked)
    }

    /// What's asked for now, if it isn't the spot `number`.
    fn changed(&mut self, number: u64) -> Option<Instead> {
        if self.control.stopped() {
            return Some(Instead::Stopped);
        }
        self.hear();
        (self.asked.number != number).then_some(Instead::Of(self.asked))
    }

    /// Whether a picture is kept that is no further from the spot `asked`
    /// than one of the frame at `time` would be.
    fn has_no_further(&self, asked: Asked, time: f64) -> bool {
        let Ask { stream, colors, .. } = asked.ask;
        let tone = self.control.options.tone.get();
        let made = (self.under_way.iter())
            .filter(|(_, made, _)| (made.stream, made.colors, made.tone) == (stream, colors, tone))
            .map(|(.., at)| *at);
        let off = |at: f64| (at - asked.ask.time).abs();
        (asked.nearest.into_iter().chain(made)).any(|at| off(at) <= off(time))
    }

    fn tell(&self, told: Told) {
        let _ = self.tells.send(told);
        changed();
    }

    /// Have the nearest picture kept show for the spot `asked`, till its own
    /// is made: whether it does, being no further off than the spot's
    /// keyframe, at `key`.
    fn stands_in(&self, asked: Asked, key: f64) -> bool {
        let stands_in = self.has_no_further(asked, key);
        if stands_in {
            let number = asked.number;
            self.tell(Told::StandsIn { number, key });
        }
        stands_in
    }

    /// Show `previewed` for the spot `number`: a frame's picture, made of a
    /// `frame` of a video stream, its number, the colors it was read as and
    /// how long it is, is kept.
    fn show(&mut self, number: u64, previewed: Previewed, frame: Option<Of>) {
        let made = frame.map(|(stream, colors, duration)| Made {
            stream,
            colors,
            tone: self.control.options.tone.get(),
            duration,
        });
        if let (Previewed::Exact(picture) | Previewed::Near(picture), Some(made)) =
            (&previewed, made)
        {
            self.made += 1;
            self.under_way.push_back((self.made, made, picture.time));
        }
        if matches!(previewed, Previewed::Exact(_) | Previewed::Nothing) {
            self.settled = Some(number);
        }
        self.tell(Told::Shows {
            number,
            previewed,
            made,
        });
    }
}

/// The pictures made, least lately shown first: those of the video read as
/// `colors`.
#[derive(Default)]
struct Kept {
    pictures: VecDeque<KeptPicture>,
    bytes: usize,
    colors: Option<ColorFormat>,
}

struct KeptPicture {
    made: Made,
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
        self.is_of(stream, tone) && at <= time && time < at + self.made.duration
    }

    /// Whether it's of the video stream `stream`, as made with `tone`.
    fn is_of(&self, stream: usize, tone: Tone) -> bool {
        self.made.stream == stream && self.made.tone == tone
    }
}

impl Kept {
    /// The video is read as `colors` from now on: those of it read otherwise
    /// are let go of.
    fn read_as(&mut self, colors: Option<ColorFormat>) {
        if self.colors != colors {
            self.clear();
            self.colors = colors;
        }
    }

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
            .filter(|kept| kept.is_of(stream, tone))
            .map(|kept| &kept.thumbnail)
            .min_by(|a, b| off(a).total_cmp(&off(b)))
    }

    /// As `nearest`, if it's no further from `time` than `other` is.
    fn no_further(&self, stream: usize, tone: Tone, time: f64, other: f64) -> Option<&Thumbnail> {
        (self.nearest(stream, tone, time))
            .filter(|kept| (kept.time - time).abs() <= (other - time).abs())
    }

    /// Keep `thumbnail`, `made` so, letting go of those least lately shown
    /// past its bound. Not one of the video read otherwise than it is now.
    fn keep(&mut self, made: Made, thumbnail: Thumbnail) {
        if made.colors != self.colors {
            return;
        }
        let time = thumbnail.time;
        if let Some(index) = (self.pictures.iter())
            .position(|kept| kept.is_of(made.stream, made.tone) && kept.thumbnail.time == time)
            && let Some(old) = self.pictures.remove(index)
        {
            self.bytes -= old.bytes();
        }
        let kept = KeptPicture { made, thumbnail };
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
    line: Line,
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
    /// What its decoder reads the video as, all along.
    colors: Option<ColorFormat>,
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
    fn new(line: Line) -> Self {
        Self {
            name: line.control.source.name(),
            line,
            work: None,
            failed: None,
        }
    }

    fn run(mut self) -> Over {
        loop {
            match self.next() {
                Ok(asked) => self.show(asked),
                Err(over) => return over,
            }
        }
    }

    fn show(&mut self, asked: Asked) {
        if self.cached(asked) {
            return;
        }
        let Ask { stream, colors, .. } = asked.ask;
        if self.failed == Some(stream) || self.open(stream, colors).is_err() {
            self.failed = Some(stream);
            self.line.show(asked.number, Previewed::Nothing, None);
            return;
        }
        let work = self.work.as_mut().expect("opened for it");
        work.preview(asked, &mut self.line, &self.name);
    }

    /// The spot to show next, or why there is none. Its decoder is let go
    /// of once nothing's been asked for a little while.
    fn next(&mut self) -> Result<Asked, Over> {
        loop {
            self.line.hear();
            let control = &self.line.control;
            if control.stopped() {
                return Err(Over::Stopped);
            }
            if let Some(asked) = self.line.unsettled() {
                return Ok(asked);
            }
            let Asked { at, number, .. } = self.line.asked;
            let idle = control.time.now().saturating_duration_since(at);
            if idle >= control.idle.pictures {
                return Err(Over::Idle { last: number });
            }
            let until = match self.work {
                Some(_) => control.idle.decoder,
                None => control.idle.pictures,
            };
            match until.checked_sub(idle).filter(|left| !left.is_zero()) {
                Some(left) => self.line.wait(left),
                None => self.let_go(),
            }
        }
    }

    /// Let go of its decoder, if it has one.
    fn let_go(&mut self) {
        if self.work.take().is_some() {
            self.line.control.hooks.opened(false);
            self.line.tell(Told::Open(false));
            self.line.control.nudge.nudge();
        }
    }

    /// Show the spot `asked` for from the frame the file's players keep
    /// there, if one's kept: whether it showed.
    fn cached(&mut self, asked: Asked) -> bool {
        let Asked { ask, number, .. } = asked;
        let control = &self.line.control;
        let Some(cache) = self.line.cache.as_ref().and_then(Weak::upgrade) else {
            return false;
        };
        let time = ask.end.map_or(ask.time, |end| ask.time.min(end)).max(0.0);
        let Some((found, till)) = cache.peek(ask.pick, ask.colors, time) else {
            return false;
        };
        let Some(image) = (image_within(&found.picture, LONG_SIDE, control.options.tone.look()))
            .inspect_err(|err| log::debug!("previewing from the cache: {err:#}"))
            .ok()
        else {
            return false;
        };
        control.hooks.cached();
        let thumbnail = Thumbnail {
            image,
            time: found.pts,
        };
        let frame = Some((ask.stream, ask.colors, till - found.pts));
        self.line.show(number, Previewed::Exact(thumbnail), frame);
        true
    }

    /// Open the file and a decoder for video stream `stream`, read as
    /// `colors`, unless they're open.
    fn open(&mut self, stream: usize, colors: Option<ColorFormat>) -> Result<()> {
        if (self.work.as_ref()).is_some_and(|w| (w.stream, w.colors) == (stream, colors)) {
            return Ok(());
        }
        self.let_go();
        let control = self.line.control.clone();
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
        // Its own, which a change for the player's frames leaves alone.
        let options = DecodeOptions {
            tone: options.tone.with_colors(colors),
            ..options.clone()
        };
        let decoder =
            VideoDecoder::on(info, &options, Threading::One, &Time::System)?.within(LONG_SIDE);
        let shared = Arc::new(Shared::new(None, 1.0));
        shared.reset_queues(shared.serial());
        self.work = Some(Work {
            time_base: f64::from(info.time_base),
            stream,
            colors,
            input,
            decoder,
            shared,
            run: None,
        });
        control.hooks.opened(true);
        self.line.tell(Told::Open(true));
        Ok(())
    }
}

impl Work {
    /// What its frames are of.
    fn of(&self) -> Of {
        (self.stream, self.colors, self.decoder.frame_duration)
    }

    /// Show the frame at the spot `asked` for, or that it won't. Another
    /// spot asked for meanwhile ends it, a picture of a frame on the way
    /// made first where one's due: a pointer that keeps moving would never
    /// show one else.
    fn preview(&mut self, asked: Asked, line: &mut Line, name: &str) {
        let Asked { ask, number, .. } = asked;
        let control = line.control.clone();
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
        if !self.goes_on_to(target) && !self.start(asked, target, line, &mut session) {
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
                    self.passed(&frame, number, line);
                } else if !self.shown(&frame, target, number, line) {
                    self.run = None;
                }
                return;
            }
            match line.changed(number) {
                Some(Instead::Stopped) => return,
                Some(Instead::Of(next)) if further && session.seek_target.is_some() => {
                    if !self.is_due(next, line) {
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
                        self.shown(&frame, target, number, line);
                    }
                    None => line.show(number, Previewed::Nothing, None),
                }
                return;
            };
            let read = packet_time(&packet, self.time_base).map(|time| time - ask.start);
            control.hooks.read(read);
            if read.is_some_and(|read| read > target + MISSING_REACH) {
                self.run = None;
                line.show(number, Previewed::Nothing, None);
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

    /// Seek to the keyframe before `target`, the spot `asked` for as
    /// clamped, and have the decoder decode from there: on
    /// from its run, where that started at the same keyframe, else from
    /// the keyframe's packet, its picture shown first where the spot is
    /// far past it and no nearer one is kept. Whether it got there: else
    /// it's shown nothing will show, or another spot's asked for.
    fn start(&mut self, asked: Asked, target: f64, line: &mut Line, session: &mut Session) -> bool {
        let Asked { ask, number, .. } = asked;
        // The file's read from elsewhere from now.
        let run = self.run.take();
        let at = prefetch::target(target, ask.start);
        if let Err(err) = self.input.seek(at, ..at) {
            log::debug!("{}: previewing {target:.2}s: {err}", session.name);
            line.show(number, Previewed::Nothing, None);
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
                        && line.changed(number).is_some() =>
                {
                    return false;
                }
                Some(_) if line.control.stopped() => return false,
                Some(_) => {}
                None => {
                    line.show(number, Previewed::Nothing, None);
                    return false;
                }
            }
        };
        let key_time = time_of(&key);
        let far = key_time.filter(|_| !self.is_close(key_time, target));
        let first = far.is_some_and(|key| !line.stands_in(asked, key));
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
        line.control.hooks.starting();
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
                let frame = Some(self.of());
                line.show(number, Previewed::Near(thumbnail), frame);
                pictured = Some(1);
            }
            self.reset();
            session.seek_target = Some(target);
            if pictured.is_some() && line.changed(number).is_some() {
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

    /// Keep the picture of `frame`, on the way to the spot `number`, to show
    /// near where the pointer is by now.
    fn passed(&self, frame: &VideoFrame, number: u64, line: &mut Line) {
        if let Some(thumbnail) = thumbnail_of(frame, self.decoder.look()) {
            let frame = Some(self.of());
            line.show(number, Previewed::Near(thumbnail), frame);
        }
    }

    /// Show `frame`, decoded for the spot `number`, at `target`: its
    /// picture, where it's the frame there or the one after it, a frame
    /// missing, and kept; else nothing. Whether it showed.
    fn shown(&self, frame: &VideoFrame, target: f64, number: u64, line: &mut Line) -> bool {
        let duration = self.decoder.frame_duration;
        let near = frame.pts <= target + duration;
        let thumbnail = near
            .then(|| thumbnail_of(frame, self.decoder.look()))
            .flatten();
        let shown = thumbnail.is_some();
        match thumbnail {
            Some(thumbnail) => line.show(number, Previewed::Exact(thumbnail), Some(self.of())),
            None => line.show(number, Previewed::Nothing, None),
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
    fn is_due(&self, next: Asked, line: &Line) -> bool {
        self.run.is_some_and(|run| {
            let since = run.pictured.map(|at| run.given - at);
            since.is_none_or(|since| since >= PICTURE_EVERY)
                && (self.decoder.position().or(run.key))
                    .is_none_or(|at| !line.has_no_further(next, at))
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
        self.shared.take_frame()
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
