//! Decodes video packets into frames, on the GPU if possible, and makes
//! pictures from them.

use std::num::NonZero;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use anyhow::{Result, bail};
use decoders::pool::Permit;
use decoders::{Decoder, Devices, Hardware, Opening, Setup, Threads};
use enhancement::Layers;
use ffmpeg::format::Pixel;
use ffmpeg::{Discard, Packet, Rational, codec, ffi, frame};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::Colors;
use filters::{Filter, Filtered, Filters};
use gpui::RenderImage;

use super::convert::{Scaler, convert, output_size, set_aspect, set_colors};
use super::demux::packet_time;
use super::hooks::Hooks as _;
use super::{DecodeOptions, Session, Shared, StreamInfo, VideoFrame, codec_name};
use crate::clock::{Clock, Time};
use crate::filtering::SharedFilters;
use crate::frame_cache::{FrameCache, Keeper, Made};
use crate::hdr;
use crate::orientation::Orientation;
use crate::picture::{Look, Picture, SharedTone};
use crate::sphere::Immersive;

#[path = "converting.rs"]
mod converting;
#[path = "costs.rs"]
mod costs;
#[path = "developing.rs"]
mod developing;
#[path = "enhanced.rs"]
mod enhanced;
#[cfg(target_os = "macos")]
#[path = "video+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "video+linux.rs"]
mod os;
#[path = "runs.rs"]
mod runs;
#[path = "twin.rs"]
mod twin;

use converting::{Converting, Job, Keep};
use costs::Costs;
use developing::Developing;
use enhanced::{Enhanced, Waiting};
use runs::{Run, Runs};
use twin::{Out, most_ahead};

/// Decoded video kept ahead of the playhead, by memory.
const VIDEO_QUEUE_BYTES: usize = 32 * 1024 * 1024;
const VIDEO_QUEUE_MIN_FRAMES: usize = 3;
const VIDEO_QUEUE_MAX_FRAMES: usize = 16;
/// A scrub this far ahead of the frame decoded last, in seconds, decodes on
/// from there rather than seeking again.
const SCRUB_AHEAD: f64 = 2.0;
/// How far past the keyframe decoding starts from a frame is, in seconds,
/// for that keyframe's picture to show first while a scrub decodes to it.
const KEYFRAME_FIRST: f64 = 0.5;
/// How far into a frame, in frames, the media's time is cut into
/// refreshes' from (`superseded`): no ratio of whole frames to refreshes
/// lines up with it.
const SLICES_FROM: f64 = 0.382;
/// Pixels a software decoding thread is given at most, past six threads:
/// a sixth of 4K.
const PIXELS_PER_THREAD: usize = 3840 * 2160 / 6;
pub(super) struct VideoDecoder {
    pub(super) index: usize,
    /// The shape of its pixels, where its container gives it.
    aspect: Option<Rational>,
    /// On the GPU where it can, from the pool.
    pub(super) decoder: Decoder,
    /// Its stream's, for its colors and the second decoder's.
    parameters: codec::Parameters,
    /// How its decoder opens, for the second decoder's.
    setup: Setup,
    /// Which way up the pictures go, from the stream's display matrix.
    pub(super) orientation: Orientation,
    /// What its stream says about a sphere that its pictures cover.
    pub(super) immersive: Immersive,
    pub(super) time_base: f64,
    pub(super) frame_duration: f64,
    pictures: Pictures,
    decoded: frame::Video,
    /// Develops ProRes RAW's frames into pictures to show.
    developing: Developing,
    /// Whether the last frame came from the hardware decoder, as last reported.
    reported: Option<bool>,
    /// Whether the last frame had alpha, as last reported.
    reported_alpha: Option<bool>,
    /// Whether a picture has come out yet, to say its size.
    sized: bool,
    /// Dolby Vision profile 7's enhancement layer, decoded beside it.
    enhanced: Option<Enhanced>,
    /// Deinterlaces, deblocks and debands frames as their block asks, a frame
    /// behind where it deinterlaces.
    filter: Filter,
    /// What the filter's set to: its player's choice.
    filters: SharedFilters,
    next_pts: f64,
    /// The time of the frame out of the decoder last since it was flushed.
    position: Option<f64>,
    /// In a scrub: whether the frame asked for has gone to the queue.
    pub(super) reached: bool,
    /// In a scrub another waits for (`waits`): its frames go on that one's
    /// way (`VideoFrame::lead`).
    pub(super) waited_for: bool,
    /// Since a frame went to the queue: the one passed over last as it
    /// ends short of where the seek goes, shown once the packets end, the
    /// seek past where the last frame starts.
    short: Option<Short>,
    /// Since the seek, the time of the last of its packets decoded with
    /// every frame made, none left out short of where the seek goes.
    made_to: Option<f64>,
    /// Told the packets ended: what it holds comes out as there's room.
    ending: bool,
    pub(super) finished: bool,
    /// How far decoding is from the keyframe it starts from.
    start: Start,
    /// The number of the pick of its track it decodes
    /// (`Shared::select_track`), which the frames it keeps are of.
    pub(super) pick: u64,
    /// Where it keeps the frames it decodes, while its player's paused.
    pub(super) keeping: Option<Keeping>,
    /// How many threads it decodes on.
    threading: Threading,
    /// What its work takes.
    costs: Costs,
    /// Woken after resting, the frames to this time are queued already:
    /// decoded on to as a seek's are, not queued again.
    pub(super) skip_to: Option<f64>,
    /// Gone on to a keyframe further on (`pass_to_keyframe`), none of its
    /// frames out yet.
    passing: bool,
    /// Makes its frames decoded on the GPU into pictures on a thread of
    /// its own (`Session::converts_apart`), started for the first; `Err`
    /// where none could be had, after which they're made here, as they
    /// are once it's gone.
    apart: Option<Result<Converting, ()>>,
    /// The runs it and a second decoder decode by turns, played faster
    /// than real time.
    runs: Runs,
}

/// Where a decoder keeps the frames it decodes, as made into pictures to
/// show as they are: not those filtered, nor those of two layers composed.
pub(super) struct Keeping {
    pub(super) cache: Arc<FrameCache>,
    /// Whom for: prefetching's playhead; else, for the player's own
    /// decoder, where its clock is after its seek.
    pub(super) keeper: Option<Keeper>,
    /// How far the nearest frame the cache refused is from its keeper's
    /// playhead, if it refused one.
    pub(super) refused: Option<f64>,
}

impl Keeping {
    /// For the player's own decoder, in `cache`.
    pub(super) fn decoder(cache: Arc<FrameCache>) -> Self {
        Self {
            cache,
            keeper: None,
            refused: None,
        }
    }
}

/// How far decoding is from the keyframe it starts from, after a seek or
/// as it opens, as to that keyframe's leading pictures: those after it
/// that go before it, an open GOP's, which refer to frames before it,
/// not decoded. They aren't given to the decoder, which would make them
/// of whatever it decoded before (VideoToolbox), or fail on them and on
/// every frame after them till the next keyframe (VideoToolbox, started
/// afresh); FFmpeg shows none of them either way.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Start {
    /// Before the keyframe.
    Keyframe,
    /// Right after it, at its time: the packets before that are its
    /// leading pictures.
    After(f64),
    /// Past them.
    Past,
}

/// What becomes of a frame decoded (`VideoDecoder::passes_over`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pass {
    Shown,
    /// Passed over, ending short of where a seek goes: shown still once
    /// the packets end with none after it, the last frame.
    Short,
    Over,
}

/// The frame passed over last as it ends short of where a seek goes,
/// with what it shows by.
struct Short {
    frame: frame::Video,
    pts: f64,
    timestamp: Option<i64>,
}

/// Makes decoded frames drawable.
struct Pictures {
    show: Show,
    /// Hardware frames copied back from the GPU.
    downloaded: frame::Video,
}

/// Makes frames in memory, or on the GPU on macOS, drawable.
struct Show {
    max_short_side: Option<u32>,
    /// The look of the player's pictures, and what kind they are.
    tone: SharedTone,
    scaler: Option<Scaler>,
    /// Hands frames to the GPU in the form the system draws them.
    frames: os::Frames,
}

/// How many threads a decoder decodes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Threading {
    /// As many as keep up with playback.
    Playback,
    /// One, for decoding in the background: each of FFmpeg's threads
    /// keeps tables of its own for the pictures it decodes, which the
    /// allocator holds on to once they're let go of.
    One,
    /// As many as keep up, even on hardware that decodes a frame at a
    /// time: its frames held back while Dolby Vision's enhancement layer,
    /// decoded apart, catches up with them, for a scrub's to be composed.
    Layered,
}

/// Open a decoder for the stream, on one of `devices` where it can.
pub(crate) fn open_video(
    parameters: &codec::Parameters,
    devices: Option<&Devices>,
) -> Result<(ffmpeg::decoder::Video, Option<Hardware>)> {
    let threads = |on_gpu| thread_count(parameters, Threading::Playback, on_gpu);
    let opening = Opening {
        devices,
        threads: &threads,
        set_up: &set_up,
    };
    Ok(decoders::open(parameters, opening)?)
}

/// What's set on a decoder's context before it opens: ProRes RAW's crop
/// left for developing it to make, which knows each sample's color, as
/// FFmpeg crops only as far as keeps the pictures' rows aligned, which
/// ProRes RAW's left edge isn't.
fn set_up(context: &mut codec::context::Context) {
    if context.id() == codec::Id::PRORES_RAW {
        // SAFETY: the context is valid and not yet opened; whether it
        // crops is a number.
        unsafe { (*context.as_mut_ptr()).apply_cropping = 0 };
    }
}

/// How a decoder of `stream` opens, on as many threads as `threading`
/// says.
pub(super) fn setup_of(stream: &StreamInfo, threading: Threading) -> Setup {
    let parameters = &stream.parameters;
    Setup {
        time_base: stream.time_base,
        frame_rate: stream.frame_rate.unwrap_or(25.0),
        threads: Threads {
            in_software: thread_count(parameters, threading, false),
            on_gpu: thread_count(parameters, threading, true),
        },
        set_up,
    }
}

/// How many threads a decoder of the stream of `parameters` decodes on,
/// `on_gpu` or not. Several files decode at once, so a few threads each
/// is plenty and keeps memory down (FFmpeg's default is one per core per
/// decoder); a picture bigger than 4K takes more, up to every core, to
/// keep up. On the GPU, a codec whose frames stand alone takes one: a
/// frame it can't decode fails as it's given, not threads later, to be
/// given to the software decoder in its place, even at the end (as frames
/// are decoded on the GPU one at a time anyway). Any does on hardware that
/// decodes a frame at a time, whose frames threads would hold back.
pub(crate) fn thread_count(
    parameters: &codec::Parameters,
    threading: Threading,
    on_gpu: bool,
) -> usize {
    if threading == Threading::One
        || (on_gpu
            && ((decoders::ONE_AT_A_TIME && threading == Threading::Playback)
                || ffmpeg_safe::CodecDescription::of(parameters.id()).intra_only))
    {
        return 1;
    }
    // SAFETY: reading the parameters' size.
    let pixels = unsafe {
        let parameters = parameters.as_ptr();
        usize::try_from((*parameters).width).unwrap_or(0)
            * usize::try_from((*parameters).height).unwrap_or(0)
    };
    threads(
        thread::available_parallelism().map_or(4, NonZero::get),
        pixels,
    )
}

/// Threads to decode a picture of `pixels` with, of `cores`: two to six,
/// or more for one bigger than 4K.
fn threads(cores: usize, pixels: usize) -> usize {
    let few = cores.clamp(2, 6);
    pixels
        .div_ceil(PIXELS_PER_THREAD)
        .clamp(few, cores.max(few))
}

impl VideoDecoder {
    /// One of the pool of this thread, for a test.
    #[cfg(test)]
    pub(super) fn new(
        stream: &StreamInfo,
        max_short_side: Option<u32>,
        hardware: bool,
    ) -> Result<Self> {
        let options = super::tests::decoding(max_short_side, hardware);
        Self::timed(stream, &options, &Time::System)
    }

    /// A player's, what decoding costs read from `time`, the player's
    /// (`Time::cost_now`).
    pub(super) fn timed(stream: &StreamInfo, options: &DecodeOptions, time: &Time) -> Result<Self> {
        Self::on(stream, options, Threading::Playback, time)
    }

    /// One decoding on as many threads as `threading` says, opened again
    /// on as many, what opening it costs read from `time`.
    pub(super) fn on(
        stream: &StreamInfo,
        options: &DecodeOptions,
        threading: Threading,
        time: &Time,
    ) -> Result<Self> {
        let (max_short_side, hardware) = (options.max_short_side, options.hardware);
        let opening = time.cost_now();
        let parameters = stream.parameters.clone();
        let setup = setup_of(stream, threading);
        let decoder = Decoder::open(&options.decoders, &parameters, hardware, setup)?;
        if decoder.width() == 0 || decoder.height() == 0 {
            bail!("video stream has no dimensions");
        }
        let frame_duration = stream.frame_rate.map_or(1.0 / 25.0, |fps| 1.0 / fps);
        Ok(Self {
            index: stream.index,
            aspect: stream.aspect,
            decoder,
            orientation: Orientation::of(&parameters),
            immersive: stream.immersive,
            parameters,
            setup,
            time_base: f64::from(stream.time_base),
            frame_duration,
            pictures: Pictures::new(max_short_side, options.tone.clone()),
            filters: options.filters.clone(),
            decoded: frame::Video::empty(),
            developing: Developing::new(hardware),
            reported: None,
            reported_alpha: None,
            sized: false,
            enhanced: None,
            filter: Filter::new(Filters::default(), frame_duration),
            next_pts: 0.0,
            position: None,
            reached: false,
            waited_for: false,
            short: None,
            made_to: None,
            ending: false,
            finished: false,
            start: Start::Keyframe,
            pick: 0,
            keeping: None,
            threading,
            costs: Costs::new(time.cost_now().saturating_duration_since(opening)),
            skip_to: None,
            passing: false,
            apart: None,
            runs: Runs::default(),
        })
    }

    /// Room for it to decode a packet in the background, waited for while
    /// playback needs the GPU.
    pub(super) fn admit(&self) -> Permit {
        self.decoder.pool().admit()
    }

    /// What showing the frame at `time` again takes, opened again, as
    /// after resting: opening it and decoding on to it from the keyframe
    /// before it, as it last did. Not known where it's decoded no frame
    /// near it lately.
    pub(super) fn wake_cost(&self, time: f64) -> Option<Duration> {
        self.costs.wake(time, self.frame_duration)
    }

    /// Whether it keeps the frames it decodes now: its player's paused,
    /// or plays beside another of the file.
    fn keeps(&self) -> bool {
        self.keeping.as_ref().is_some_and(|k| k.cache.takes())
    }

    /// How the frames it makes now are made, as kept.
    pub(super) fn made(&self) -> Made {
        Made {
            pick: self.pick,
            look: self.look(),
        }
    }

    /// How the frames it makes now look.
    pub(super) fn look(&self) -> Look {
        self.pictures.show.tone.look()
    }

    /// Whether it may be let go of to follow another player of the file:
    /// with room for a frame, and none of its own out of it but the one
    /// made apart, none held, due from its twin, or decoded again after
    /// resting; its frames kept as they show, not Dolby Vision's two
    /// layers.
    pub(super) fn may_follow(&self, shared: &Shared) -> bool {
        !self.finished
            && self.skip_to.is_none()
            && self.runs.is_empty()
            && self.runs.held.is_empty()
            && self.short.is_none()
            && self.enhanced.is_none()
            && self.queued(shared) < self.max_queued_frames()
    }

    /// How many threads it decodes on.
    pub(super) fn threads(&self) -> i32 {
        // SAFETY: reading a number of the open decoder's context.
        unsafe { (*self.decoder.as_ptr()).thread_count }
    }

    /// The time of the frame out of it last since it was flushed.
    pub(super) fn position(&self) -> Option<f64> {
        self.position
    }

    /// Whether it decodes Dolby Vision's enhancement layer with it.
    pub(super) fn has_layers(&self) -> bool {
        self.enhanced.is_some()
    }

    /// Decode Dolby Vision profile 7's enhancement layer with it, if
    /// `stream` has one among `streams`.
    pub(super) fn with_layers(mut self, stream: &StreamInfo, streams: &[StreamInfo]) -> Self {
        let streams: Vec<_> = streams.iter().map(StreamInfo::as_layer).collect();
        let threads = thread_count(&stream.parameters, Threading::Playback, false);
        self.enhanced = Layers::of(stream.as_layer(), self.frame_duration, &streams, threads)
            .map(Enhanced::new);
        if self.enhanced.is_some()
            && self.decoder.hardware().is_some()
            && decoders::ONE_AT_A_TIME
            && self.threading == Threading::Playback
        {
            self.threading = Threading::Layered;
            self.setup = setup_of(stream, self.threading);
            self.decoder.set_threads(self.setup.threads);
        }
        self
    }

    /// Its pictures made no more than `long` pixels across their longer
    /// side, nor bigger than its resolution limit lets them be.
    pub(super) fn within(mut self, long: u32) -> Self {
        let (width, height) = self.display_size();
        let longer = width.max(height);
        if longer > long {
            let shorter = u64::from(width.min(height));
            let side = (shorter * u64::from(long)).div_ceil(u64::from(longer)) as u32;
            self.pictures.show.max_short_side = Some(side.max(2));
        }
        self
    }

    /// The stream of its enhancement layer, when that has one of its own,
    /// whose packets come with its own.
    pub(super) fn layer_stream(&self) -> Option<usize> {
        self.enhanced.as_ref()?.stream()
    }

    pub(super) fn codec_name(&self) -> String {
        codec_name(self.decoder.id())
    }

    pub(super) fn display_size(&self) -> (u32, u32) {
        self.shown_size(self.decoder.width(), self.decoder.height())
    }

    /// The size a picture `width` by `height` shows at.
    fn shown_size(&self, width: u32, height: u32) -> (u32, u32) {
        output_size(
            width,
            height,
            self.aspect.unwrap_or_else(|| self.decoder.aspect_ratio()),
            self.pictures.show.max_short_side,
        )
    }

    /// Keep roughly `VIDEO_QUEUE_BYTES` of decoded frames ready.
    pub(super) fn max_queued_frames(&self) -> usize {
        let (w, h) = self.display_size();
        let frame_bytes = (w as usize * h as usize * 4).max(1);
        (VIDEO_QUEUE_BYTES / frame_bytes).clamp(VIDEO_QUEUE_MIN_FRAMES, VIDEO_QUEUE_MAX_FRAMES)
    }

    /// Whether the frame at `pts` was queued before the decoder rested
    /// (`skip_to`); past those, it forgets them.
    fn queued_already(&mut self, pts: f64) -> bool {
        let Some(to) = self.skip_to else {
            return false;
        };
        if pts <= to + self.frame_duration / 2.0 {
            return true;
        }
        self.skip_to = None;
        false
    }

    /// After a seek. A hardware decoder that keeps the frames it refers
    /// to itself (VideoToolbox) is opened again at the next keyframe unless
    /// that one starts afresh (`Decoder::reset`).
    pub(super) fn reset(&mut self) {
        self.decoder.reset();
        if let Some(enhanced) = &mut self.enhanced {
            enhanced.reset();
        }
        self.filter.reset();
        self.ending = false;
        self.finished = false;
        self.position = None;
        self.short = None;
        self.made_to = None;
        self.start = Start::Keyframe;
        self.skip_to = None;
        self.costs.reset();
        self.passing = false;
        self.runs.clear();
        if let Some(twin) = self.runs.twin() {
            twin.clear();
        }
        self.retarget();
    }

    /// Go on from a keyframe further on than the packets it was given,
    /// those between passed over (`Demuxer::pass_to_keyframe`).
    pub(super) fn pass_to_keyframe(&mut self) {
        self.reset();
        self.passing = true;
    }

    /// Whether it can go on to a keyframe further on, the clock at `now`:
    /// only behind, the frame out last due already, and not while the one
    /// it went on to last has no frame out, which would come out no sooner
    /// for it.
    pub(super) fn may_pass(&self, now: f64) -> bool {
        !self.passing && self.position.is_none_or(|time| time <= now)
    }

    /// How long a frame takes to come out of the decoder after its packet
    /// goes in, as the last one did.
    pub(super) fn latency(&self) -> Duration {
        self.costs.latency()
    }

    /// Note a frame out at `pts`: what it took to come out, by the
    /// player's `time` (`Time::cost_now`), and that those before it, left
    /// out, never will.
    fn came_out(&mut self, pts: f64, time: &Time) {
        self.passing = false;
        self.costs.came_out(pts, self.frame_duration / 2.0, time);
    }

    /// Whether a scrub to `time` decodes on to it: it is ahead of the frame
    /// decoded last (or, before any, of where the last seek was going), and
    /// not far.
    pub(super) fn reaches(&self, time: f64, target: Option<f64>) -> bool {
        self.position
            .or(target)
            .is_some_and(|from| time >= from && time - from <= SCRUB_AHEAD)
    }

    /// Head for another frame of a scrub without seeking.
    pub(super) fn retarget(&mut self) {
        self.reached = false;
        self.waited_for = false;
    }

    /// A scrub waits for the one under way: what that one decodes from
    /// now on goes on its way (`VideoFrame::lead`).
    pub(super) fn be_waited_for(&mut self) {
        self.waited_for = true;
    }

    /// Decode `packet`, noting what decoding it took (`wake_cost`): not
    /// making its frames into pictures, which a seek doesn't for those
    /// before where it goes.
    pub(super) fn decode(&mut self, packet: &Packet, session: &Session) {
        self.costs.next_packet();
        // What the twin's decoding took isn't known here.
        if self.decode_packet(packet, session) {
            return;
        }
        let own = packet.stream() == self.index;
        let time = (packet_time(packet, self.time_base))
            .filter(|_| own)
            .map(|time| time - session.start_offset());
        let referred_to = (self.decoder.keyframes())
            .zip(packet.data())
            .is_none_or(|(keyframes, data)| keyframes.referred_to(data));
        let key = own && packet.is_key();
        self.costs.decoded(time, key, own && referred_to);
    }

    /// Whether it's given to the twin.
    fn decode_packet(&mut self, packet: &Packet, session: &Session) -> bool {
        if packet.stream() != self.index {
            // The enhancement layer's own stream.
            if let Some(enhanced) = &mut self.enhanced {
                enhanced.decode(packet);
            }
            self.release(session);
            return false;
        }
        self.note_playing(session);
        let slowed = session.shared.hooks().decoding_takes();
        // Its enhancement layer first, for its frames to be there.
        if let Some(enhanced) = &mut self.enhanced
            && enhanced.stream().is_none()
        {
            enhanced.decode(packet);
        }
        if self.leads(packet) {
            session.shared.hooks().take(session.shared.time(), slowed);
            self.release(session);
            return false;
        }
        if packet.is_key()
            && (self.decoder.keyframes())
                .zip(packet.data())
                .is_some_and(|(keyframes, data)| keyframes.closes(data))
        {
            self.next_run(session);
        }
        let apart = self.runs.at_twin();
        // A decode a test slowed costs what it was slowed by, however far
        // the test steps the player's time meanwhile: its frame comes out
        // as much later as the time it took.
        let slowed_from = (!apart && !slowed.is_zero()).then(|| {
            let started = session.shared.time().cost_now();
            session.shared.hooks().take(session.shared.time(), slowed);
            self.costs.add(slowed);
            started
        });
        // Frames other frames don't refer to aren't decoded on the way to a
        // seek's target, as they wouldn't be shown: it gets there sooner.
        // Nor, played faster than real time, those due already, which
        // would show late if at all, and keep the frames after them later.
        let time = packet_time(packet, self.time_base).map(|time| time - session.start_offset());
        let before_target = (session.seek_target.into_iter().chain(self.skip_to))
            .any(|target| time.is_some_and(|time| time + 2.0 * self.frame_duration <= target));
        let clock = session.shared.clock();
        let late = !session.scrub
            && clock.runs_fast()
            && time.is_some_and(|time| time + self.frame_duration < clock.now());
        let left_out = before_target || late;
        if !left_out && let Some(time) = time {
            self.made_to = Some(self.made_to.map_or(time, |made| made.max(time)));
        }
        if let Some(time) = time {
            let given = slowed_from.unwrap_or_else(|| session.shared.time().cost_now());
            self.costs.went_in(time, given);
        }
        if apart {
            self.runs.give(twin::Job::Packet {
                packet: packet.clone(),
                left_out,
            });
            return true;
        }
        self.decoder.set_skip_frame(if left_out {
            Discard::NonReference
        } else {
            Discard::Default
        });
        let started = session.shared.time().cost_now();
        session.shared.hooks().decoding();
        self.decoder.send(packet);
        let took = (session.shared.time().cost_now()).saturating_duration_since(started);
        self.costs.add(took);
        self.drain(session);
        false
    }

    /// Tell the pool what playback takes of the hardware, where it's a
    /// player's decoder on the GPU and its clock runs.
    fn note_playing(&self, session: &Session) {
        let clock = session.shared.clock();
        if self.threading == Threading::One || !clock.is_running() {
            return;
        }
        self.decoder.report_playing(clock.pace().max(1.0));
    }

    /// Whether `packet` is a leading picture of the keyframe decoding
    /// starts from, noting how far decoding is from it.
    fn leads(&mut self, packet: &Packet) -> bool {
        let time = packet_time(packet, self.time_base);
        match self.start {
            Start::Keyframe if packet.is_key() => {
                self.start = time.map_or(Start::Past, Start::After);
            }
            Start::After(keyframe) if time.is_some_and(|time| time < keyframe) => return true,
            Start::After(_) => self.start = Start::Past,
            Start::Keyframe | Start::Past => {}
        }
        false
    }

    /// The packets ended: take what the decoder holds, as the frames
    /// queued have room for it, again till it's all out, then finished;
    /// the last frame shown where a seek's past where it starts.
    pub(super) fn finish(&mut self, session: &Session) {
        if !self.ending {
            self.runs.end_twins();
            self.decoder.send_eof();
            self.ending = true;
        }
        if !self.drain(session) {
            return;
        }
        // The last run's frames all out, it ends; then every run's frames
        // are queued, in turn, before what follows.
        self.runs.end_own();
        self.pump(session);
        if !self.runs.is_empty() {
            return;
        }
        // Past where the last frame starts, a seek shows that frame, kept
        // as showing from its own time: the frame before it may not have
        // been decoded, as one none refer to that short of the seek isn't
        // (`decode`). Not where a packet after it made no frame: what's
        // after it is damaged, not its end.
        if let Some(short) = self.short.take()
            && (self.made_to).is_none_or(|time| time < short.pts + self.frame_duration / 2.0)
        {
            self.decoded = short.frame;
            self.show_decoded(short.pts, short.timestamp, None, false, session);
        }
        let rest = self.filter.finish();
        self.show_filtered(rest, false, session);
        if let Some(enhanced) = &mut self.enhanced {
            enhanced.finish();
        }
        self.release(session);
        self.converted();
        self.finished = true;
        session.shared.set_video_ended(session.serial);
    }

    /// Note in the media info whether frames come from the GPU.
    fn report(&mut self, hardware: bool, session: &Session) {
        let api = self.decoder.hardware().map(|hardware| hardware.api);
        self.report_from(hardware, api, session);
    }

    /// As `report`, its decoder on `api`'s hardware, if any.
    fn report_from(&mut self, hardware: bool, api: Option<&'static str>, session: &Session) {
        let before = self.reported.replace(hardware);
        if before == Some(hardware) {
            return;
        }
        let shown = api.filter(|_| hardware);
        match (shown, api) {
            (Some(api), _) => log::info!("{}: decoding video with {api}", session.name),
            (None, Some(api)) => log::info!(
                "{}: {api} can't decode this video; decoding in software",
                session.name
            ),
            // Given up on the GPU.
            (None, None) if before == Some(true) => {
                log::info!("{}: decoding video in software", session.name);
            }
            (None, None) => {}
        }
        session
            .shared
            .update_info(move |info| info.hardware = shown);
    }

    /// Say the size the first picture shows at, `width` x `height` as it's
    /// drawn, where it isn't the one its stream gives: ProRes RAW's,
    /// cropped as it's developed.
    fn report_size(&mut self, (width, height): (u32, u32), session: &Session) {
        if std::mem::replace(&mut self.sized, true) {
            return;
        }
        let size = self.shown_size(width, height);
        if size != self.display_size() {
            session
                .shared
                .update_info(move |info| info.video_size = Some(size));
        }
    }

    /// Say whether the video's frames have alpha, as they change.
    fn report_alpha(&mut self, alpha: bool, session: &Session) {
        if self.reported_alpha.replace(alpha) != Some(alpha) {
            session.shared.update_info(move |info| info.alpha = alpha);
        }
    }

    /// Take the frames the decoder has: whether that's all it has now, or
    /// all at the end, as against waiting for room.
    fn drain(&mut self, session: &Session) -> bool {
        loop {
            if self.ending && self.queued(session.shared) >= self.max_queued_frames() {
                return false;
            }
            if !self.decoder.receive(&mut self.decoded) {
                session.shared.hooks().own_decoded(&self.decoder);
                return true;
            }
            // Its run's frames wait for the twin's before them.
            if !self.runs.is_empty() {
                let frame = std::mem::replace(&mut self.decoded, frame::Video::empty());
                self.runs.hold(frame);
                continue;
            }
            self.took(session);
        }
    }

    /// Show the frame decoded, as it comes out, unless it's passed over.
    fn took(&mut self, session: &Session) {
        set_aspect(&mut self.decoded, self.aspect);
        set_colors(&mut self.decoded, Colors::of_parameters(&self.parameters));
        let on_gpu = decoders::is_hardware_frame(&self.decoded);
        self.report(on_gpu, session);
        self.report_alpha(ffmpeg_safe::has_alpha(&self.decoded), session);

        let timestamp = self.decoded.timestamp();
        let pts = timestamp
            .map(|ts| ts as f64 * self.time_base - session.start_offset())
            .unwrap_or(self.next_pts);
        self.next_pts = pts + self.frame_duration;
        let after = self.position.replace(pts);
        self.came_out(pts, session.shared.time());

        // A scrub far past the keyframe it decodes from shows that
        // first, the first frame it decodes, while its own decodes.
        let lead = session.scrub
            && session.leads
            && after.is_none()
            && !self.reached
            && (session.seek_target).is_some_and(|target| target - pts >= KEYFRAME_FIRST);
        match if lead {
            Pass::Shown
        } else {
            self.passes_over(pts, session)
        } {
            Pass::Shown => self.short = None,
            Pass::Short => {
                // Kept by swapping, as the next frame decoded takes
                // the place of the one before.
                let frame = self
                    .short
                    .take()
                    .map_or_else(frame::Video::empty, |s| s.frame);
                let frame = std::mem::replace(&mut self.decoded, frame);
                self.short = Some(Short {
                    frame,
                    pts,
                    timestamp,
                });
                return;
            }
            Pass::Over => return,
        }
        self.show_decoded(pts, timestamp, after, lead || self.waited_for, session);
    }

    /// Show the frame decoded, at `pts`, after the one at `after`: one on
    /// a scrub's way, a `lead`, or not.
    fn show_decoded(
        &mut self,
        pts: f64,
        timestamp: Option<i64>,
        after: Option<f64>,
        lead: bool,
        session: &Session,
    ) {
        let on_gpu = decoders::is_hardware_frame(&self.decoded);
        // ProRes RAW is developed once it's to be shown.
        let draws = self.pictures.show.frames.develops_raw();
        let developed = self.developing.develop(&mut self.decoded, draws, session);
        let Some((raw, size)) = developed else {
            return;
        };
        let on_gpu = on_gpu && !raw;
        self.report_size(size, session);
        // Read once: what the frame's kept as goes by what it's labeled as.
        let look = self.look();
        // Those of two layers once they're composed, or not.
        if !raw && self.enhanced.is_none() {
            relabel(&mut self.decoded, look);
        }
        // ProRes RAW, and Dolby Vision's two layers, are shown as they
        // are.
        let filters = self.filters.get();
        self.filter.set(filters);
        if filters.any() && !raw && self.enhanced.is_none() {
            let made = self.filtered(pts, session.scrub);
            self.show_filtered(made, lead, session);
        } else if let Some(enhanced) = &mut self.enhanced
            && let Some(frame) = reference(&self.decoded)
        {
            enhanced.wait(Waiting {
                frame,
                pts,
                timestamp,
                on_gpu,
                lead,
            });
            self.release(session);
        } else {
            if on_gpu && session.converts_apart {
                let keep = self.keep_of(after, look, session);
                let frame = reference(&self.decoded);
                if let Some(converting) = self.apart(session)
                    && let Some(frame) = frame
                {
                    let job = Job {
                        frame,
                        on_gpu,
                        pts,
                        timestamp,
                        serial: session.serial,
                        lead,
                        look,
                        keep,
                    };
                    // Made here where it's gone.
                    if converting.convert(job) {
                        return;
                    }
                }
            }
            let keeps = self.keeps();
            self.pictures.show.frames.set_kept(keeps);
            if let Some(picture) = self.pictures.picture(&self.decoded, on_gpu, look, session) {
                self.keep(pts, timestamp, &picture, after, look, session);
                self.queue(
                    VideoFrame {
                        pts,
                        timestamp,
                        serial: session.serial,
                        picture,
                        second_field: false,
                        lead,
                    },
                    session,
                );
            }
        }
    }

    /// The thread its frames decoded on the GPU are made into pictures on
    /// (`Session::converts_apart`), started for the first; none where it
    /// can't be had.
    fn apart(&mut self, session: &Session) -> Option<&Converting> {
        if !session.converts_apart {
            return None;
        }
        let show = &self.pictures.show;
        let apart = self.apart.get_or_insert_with(|| {
            let tone = show.tone.clone();
            Converting::spawn(
                session.shared.clone(),
                session.name,
                show.max_short_side,
                tone,
            )
            .ok_or(())
        });
        apart.as_ref().ok()
    }

    /// Whether it decodes every other run of frames on a second decoder
    /// now (`Twin`): played faster than real time, on hardware that
    /// decodes a frame at a time, a single layer, not scrubbing, and that
    /// decoder not gone.
    fn twins_now(&self, session: &Session) -> bool {
        decoders::ONE_AT_A_TIME
            && self.decoder.hardware().is_some()
            && self.threading == Threading::Playback
            && self.enhanced.is_none()
            && !session.scrub
            && session.shared.clock().runs_fast()
            && !self.runs.is_lost()
    }

    /// Whether its second decoder is there to decode a run, started for
    /// the first.
    fn twin_ready(&mut self, session: &Session) -> bool {
        let (pool, parameters, setup) = (self.decoder.pool(), &self.parameters, self.setup);
        self.runs.ready(|| {
            let twin = twin::spawn(
                Arc::clone(pool),
                parameters.clone(),
                setup,
                session.shared.clone(),
                session.name,
                most_ahead(parameters),
            );
            if let Some(twin) = &twin {
                session.shared.hooks().twin_starts(twin);
            }
            twin
        })
    }

    /// At a keyframe that closes off those before it, a run starts: the
    /// twin's where its own decoder had the one before and two decoders
    /// are wanted, else its own's, the run before ended where it was the
    /// other's.
    fn next_run(&mut self, session: &Session) {
        let twins = self.twins_now(session);
        match self.runs.last() {
            Some(Run { twin: true, .. }) => {
                self.runs.end_twins();
                self.runs.start(false);
            }
            None | Some(Run { twin: false, .. }) if twins && self.twin_ready(session) => {
                self.end_own_run(session);
                self.runs.start(true);
            }
            None => self.let_twin_go(session),
            // Its own run goes on.
            Some(_) => {}
        }
    }

    /// Decoding alone where two decoders aren't wanted, let go of the
    /// second.
    fn let_twin_go(&mut self, session: &Session) {
        if !self.twins_now(session) {
            self.runs.let_twin_go();
        }
    }

    /// End its own decoder's run, the twin to decode the next: the frames
    /// it holds of it come out, behind the twin's runs before them, if
    /// any; and it's ready for its next, from a keyframe that closes off
    /// those before it.
    fn end_own_run(&mut self, session: &Session) {
        self.decoder.send_eof();
        self.drain(session);
        self.decoder.reset();
        self.runs.end_own();
    }

    /// Queue the frames of the runs given out, a run's after the one's
    /// before, as the frames queued have room: whether any went, or a run
    /// ended. Its own run alone left, none of it held, it decodes alone
    /// again.
    pub(super) fn pump(&mut self, session: &Session) -> bool {
        let mut any = false;
        while !self.runs.is_empty() {
            if self.runs.is_own_alone() {
                self.runs.clear();
                self.let_twin_go(session);
                break;
            }
            if self.queued(session.shared) >= self.max_queued_frames() {
                break;
            }
            match self.runs.take() {
                Some(Out::Frame(frame)) => {
                    self.decoded = frame;
                    self.took(session);
                }
                Some(Out::Ended) => {}
                None => break,
            }
            any = true;
        }
        any
    }

    /// Whether it takes another packet: where the frames queued have room;
    /// the run it's given going to the twin, where that's given fewer than
    /// `PACKETS_AHEAD` it hasn't started on; or, of its own held behind the
    /// twin's, where it holds fewer frames than the twin decodes ahead.
    pub(super) fn takes(&self, shared: &Shared) -> bool {
        (self.runs.takes()).unwrap_or_else(|| self.queued(shared) < self.max_queued_frames())
    }

    /// Whether every frame of the packets given is queued, or passed
    /// over, as far as its decoders let them out: none held, and the
    /// twin's all taken.
    pub(super) fn all_out(&self) -> bool {
        self.runs.all_out()
    }

    /// Wait till the picture of the frame made apart last, if any, is
    /// queued: before another's queued, so they go in order, and before
    /// the queue's renumbered, carried over or said to have them all.
    pub(super) fn converted(&self) {
        if let Some(Ok(converting)) = &self.apart {
            converting.wait();
        }
    }

    /// How many frames are queued in `shared`, with the one made apart, if
    /// any: what the queue's room is counted by.
    pub(super) fn queued(&self, shared: &Shared) -> usize {
        let apart = match &self.apart {
            Some(Ok(converting)) => converting.in_flight(),
            _ => 0,
        };
        shared.queued_frames() + apart
    }

    /// Queue `frame`, made here, after the one made apart, if any.
    fn queue(&self, frame: VideoFrame, session: &Session) {
        self.converted();
        session.shared.push_frame(frame);
    }

    /// The frames made of the frame decoded, at `pts`, filtered as its
    /// block asks, and of those before it held for it: its fields' frames,
    /// where it's deinterlaced, the frame before's once it's come. A
    /// scrub's frame alone shows, at once: its first field's.
    fn filtered(&mut self, pts: f64, scrub: bool) -> Vec<Filtered> {
        if !scrub {
            return self.filter.push(&self.decoded, pts);
        }
        self.filter.reset();
        let mut made = self.filter.push(&self.decoded, pts);
        made.extend(self.filter.finish());
        made.truncate(1);
        made
    }

    /// Whether the frame decoded at `pts`, not a scrub's keyframe shown
    /// first, is passed over: one ending short of the seek's target, or
    /// queued before the decoder rested; for a scrub, any but the frame
    /// asked for; else one late while others wait to be shown.
    fn passes_over(&mut self, pts: f64, session: &Session) -> Pass {
        let before_target = if self.queued_already(pts) {
            Pass::Over
        } else if self.falls_short(pts, session) {
            Pass::Short
        } else {
            Pass::Shown
        };
        if session.scrub {
            // The frame asked for alone, and that keyframe: the others on
            // its way would have the picture jump about, and that one
            // shows only where it's nearer than the frame shown
            // (`player::take`), maybe seconds back and of another shot.
            if before_target != Pass::Shown {
                return before_target;
            }
            if self.reached {
                return Pass::Over;
            }
            self.reached = true;
            return Pass::Shown;
        }
        // Skip conversion for frames that end before the seek target.
        if before_target != Pass::Shown {
            return before_target;
        }
        // Played faster than the screen refreshes, of the frames due
        // within a refresh's time the last alone shows: the rest are left
        // unmade. Not where frames are filtered, a filter going from one
        // to the next, nor composed; nor once the packets end, so the
        // last frame shows.
        if !self.ending
            && self.enhanced.is_none()
            && !self.filters.get().any()
            && let Some(refresh) = session.shared.refresh_length()
            && superseded(pts, self.frame_duration, session.shared.clock(), refresh)
        {
            return Pass::Over;
        }
        // Skip frames whose time has already passed while something else
        // is still waiting to be shown (the UI isn't keeping up, e.g. the
        // window is hidden). With nothing queued, show it anyway so a
        // decoder that is slower than real time still puts pictures on
        // screen.
        let late = pts + self.frame_duration < session.shared.clock().now();
        if late && self.queued(session.shared) > 0 {
            Pass::Over
        } else {
            Pass::Shown
        }
    }

    /// Whether the frame decoded at `pts` is short of where the seek goes:
    /// before the frame it goes to, or, where it goes to a time, ending by
    /// then.
    fn falls_short(&self, pts: f64, session: &Session) -> bool {
        if let Some((frame, timestamp)) = session.seek_frame.zip(self.decoded.timestamp()) {
            return timestamp < frame;
        }
        (session.seek_target).is_some_and(|target| pts + self.frame_duration <= target)
    }

    /// Show the frames `made` by filtering, each at its own time, a
    /// field's halfway to the frame after it's from; on a scrub's way, a
    /// `lead`, or not.
    ///
    /// Of the frame a seek goes to again (`SeekMode::Frame`), the first
    /// field is left out where the second was the one on screen.
    fn show_filtered(&mut self, made: Vec<Filtered>, lead: bool, session: &Session) {
        let again = session.seek_frame.and(session.seek_target);
        let second = (made.iter().find(|field| field.second))
            .map(|field| field.time)
            .filter(|&second| again.is_some_and(|to| second <= to));
        let look = self.look();
        for filtered in made {
            if second.is_some_and(|second| filtered.time < second) {
                continue;
            }
            let frame = &filtered.frame;
            let on_gpu = decoders::is_hardware_frame(frame);
            if let Some(picture) = self.pictures.picture(frame, on_gpu, look, session) {
                self.queue(
                    VideoFrame {
                        pts: filtered.time,
                        timestamp: frame.timestamp(),
                        serial: session.serial,
                        picture,
                        second_field: filtered.second,
                        lead,
                    },
                    session,
                );
            }
        }
    }

    /// Show the frames waiting whose enhancement layer has been decoded,
    /// composed with it, and those whose won't be, without. A scrub
    /// doesn't wait.
    fn release(&mut self, session: &Session) {
        while let Some((mut waiting, layer)) =
            (self.enhanced.as_mut()).and_then(|enhanced| enhanced.take(session.scrub))
        {
            let look = self.look();
            relabel(&mut waiting.frame, look);
            let (frame, on_gpu) = (&waiting.frame, waiting.on_gpu);
            // The layer is Dolby Vision's, which the format picked replaces.
            let picture = layer
                .filter(|_| look.colors.is_none())
                .zip(self.enhanced.as_mut())
                .and_then(|(layer, enhanced)| {
                    (self.pictures).composed((frame, on_gpu), &layer, enhanced, look, session)
                })
                .or_else(|| self.pictures.picture(frame, on_gpu, look, session));
            if let Some(picture) = picture {
                self.queue(
                    VideoFrame {
                        pts: waiting.pts,
                        timestamp: waiting.timestamp,
                        serial: session.serial,
                        picture,
                        second_field: false,
                        lead: waiting.lead,
                    },
                    session,
                );
            }
        }
    }

    /// Keep the frame at `pts`, decoded on from the one at `after`, if
    /// it's kept anywhere and that takes frames now; converted as `look`
    /// was before it was, so one converted as it changed isn't said to
    /// look as it does after.
    fn keep(
        &mut self,
        pts: f64,
        timestamp: Option<i64>,
        picture: &Picture,
        after: Option<f64>,
        look: Look,
        session: &Session,
    ) {
        let Some(keep) = self.keep_of(after, look, session) else {
            return;
        };
        let around = keep.keeper.around;
        if !keep.keep(pts, timestamp, picture)
            && let Some(keeping) = self.keeping.as_mut()
        {
            let far = (pts - around).abs();
            keeping.refused = Some(keeping.refused.map_or(far, |nearest| nearest.min(far)));
        }
    }

    /// Where the frame decoded, from the one at `after`, converted as
    /// `look` says, is kept, if it's kept anywhere and that takes frames
    /// now.
    fn keep_of(&self, after: Option<f64>, look: Look, session: &Session) -> Option<Keep> {
        let keeping = self.keeping.as_ref().filter(|k| k.cache.takes())?;
        Some(Keep {
            cache: keeping.cache.clone(),
            made: Made {
                pick: self.pick,
                look,
            },
            keeper: keeping.keeper.unwrap_or_else(|| {
                let clock = session.shared.clock();
                Keeper {
                    taker: session.shared.taker(),
                    seek: session.serial,
                    around: clock.now(),
                    playing: clock.is_running(),
                }
            }),
            duration: self.frame_duration,
            after,
        })
    }

    /// Decode a single picture, used for embedded cover art.
    pub(super) fn decode_still(&mut self, packet: &Packet) -> Option<Arc<RenderImage>> {
        self.decoder.send(packet);
        self.decoder.send_eof();
        if !self.decoder.receive(&mut self.decoded) {
            return None;
        }
        let look = self.look();
        let show = &mut self.pictures.show;
        convert(&mut show.scaler, show.max_short_side, &self.decoded, look)
            .inspect_err(|err| log::warn!("cover art conversion failed: {err:#}"))
            .ok()
    }
}

/// Whether the frame at `pts`, `duration` long, is passed over by every
/// refresh, `refresh` seconds long, of a screen showing frames by `clock`:
/// played faster than that refreshes, the frame after it comes due within
/// the same refresh's time of the media, which a refresh as long as a
/// frame or shorter never has. Those times are counted from
/// `SLICES_FROM` of a frame in, so no frame falls on the line between two,
/// where a rounding would take it for either. A frame due already isn't:
/// decoded behind the clock, each refresh shows the frame out last. It goes by
/// the player's own speed: a pause that is skipped can be over by the time the
/// frame shows.
fn superseded(pts: f64, duration: f64, clock: &Clock, refresh: f64) -> bool {
    let rate = clock.rate();
    let media = rate * refresh;
    if rate <= 1.0 || !clock.is_running() || !media.is_finite() || pts < clock.now() {
        return false;
    }
    let slice = |time: f64| ((time + SLICES_FROM * duration) / media).floor();
    slice(pts) == slice(pts + duration)
}

/// Label `frame` as `look` says its video is read, if that says.
fn relabel(frame: &mut frame::Video, look: Look) {
    if let Some(colors) = look.colors {
        colors.relabel(frame);
    }
}

/// Another reference to `frame`'s pictures, which aren't copied.
fn reference(frame: &frame::Video) -> Option<frame::Video> {
    let mut copy = frame::Video::empty();
    // SAFETY: both frames are valid, and the new one is blank.
    let referenced = unsafe { ffi::av_frame_ref(copy.as_mut_ptr(), frame.as_ptr()) };
    (referenced >= 0).then_some(copy)
}

impl Pictures {
    /// Making pictures no more than `max_short_side` short, saying in `tone`
    /// what kind they are.
    fn new(max_short_side: Option<u32>, tone: SharedTone) -> Self {
        Self {
            show: Show {
                max_short_side,
                tone,
                scaler: None,
                frames: os::Frames::default(),
            },
            downloaded: frame::Video::empty(),
        }
    }

    /// Make a decoded frame drawable, as `look` says where it's converted
    /// here. One with alpha is copied back from the GPU, as the surfaces
    /// drawn from there have none.
    fn picture(
        &mut self,
        frame: &frame::Video,
        on_gpu: bool,
        look: Look,
        session: &Session,
    ) -> Option<Picture> {
        session.shared.hooks().converting(session.shared.time());
        let show = &mut self.show;
        if on_gpu
            && !ffmpeg_safe::has_alpha(frame)
            && let Some(made) = show.frames.on_gpu(frame, show.max_short_side, session)
        {
            show.tone.offer(hdr::offered(frame));
            return Some(Picture::Frame(made));
        }
        // Frames left on the GPU are copied back to draw.
        let frame = if on_gpu {
            if let Err(err) = decoders::download(frame, &mut self.downloaded) {
                log::warn!("{err:#}");
                return None;
            }
            &self.downloaded
        } else {
            frame
        };
        self.show.in_memory(frame, look, session)
    }

    /// Make a picture of Dolby Vision's two layers composed, the frame of
    /// the first on the GPU or not; `None` if they don't compose.
    fn composed(
        &mut self,
        (base, on_gpu): (&frame::Video, bool),
        layer: &frame::Video,
        enhanced: &mut Enhanced,
        look: Look,
        session: &Session,
    ) -> Option<Picture> {
        let base = if on_gpu {
            decoders::download(base, &mut self.downloaded)
                .inspect_err(|err| log::warn!("{err:#}"))
                .ok()?;
            &self.downloaded
        } else {
            base
        };
        let composed = enhanced.compose(base, layer, session)?;
        self.show.in_memory(composed, look, session)
    }
}

impl Show {
    /// Make a frame in memory drawable: one with alpha as BGRA, which
    /// keeps it, where the GPU's forms don't.
    fn in_memory(
        &mut self,
        frame: &frame::Video,
        look: Look,
        session: &Session,
    ) -> Option<Picture> {
        let is_raw = frame.format() == Pixel::BAYER_RGGB16LE;
        if !is_raw {
            self.tone.offer(hdr::offered(frame));
        }
        if !ffmpeg_safe::has_alpha(frame)
            && let Some(frame) = self.frames.in_memory(frame, self.max_short_side, session)
        {
            return Some(Picture::Frame(frame));
        }
        // ProRes RAW's mosaic the GPU failed to take; the next is
        // developed on the CPU.
        if is_raw {
            return None;
        }
        convert(&mut self.scaler, self.max_short_side, frame, look)
            .inspect_err(|err| log::warn!("video conversion failed: {err:#}"))
            .ok()
            .map(Picture::Image)
    }
}

#[cfg(test)]
#[path = "tests/video_hooks.rs"]
mod hooks;

#[cfg(test)]
#[path = "tests/video.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/video_samples.rs"]
mod samples;
