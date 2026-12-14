//! Decoding video: packets into frames, on the GPU when it can, made into
//! pictures to show.

use std::collections::VecDeque;
use std::num::NonZero;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use ffmpeg::format::Pixel;
use ffmpeg::{Discard, Packet, Rational, codec, ffi, frame};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::Colors;
use filters::{Filter, Filtered, Filters};
use gpui::RenderImage;

use super::base_layer::BaseLayer;
use super::convert::{Scaler, convert, output_size, set_aspect, set_colors};
use super::demux::packet_time;
use super::keyframe::Keyframes;
use super::layers::{Found, Layers};
use super::{Session, Shared, StreamInfo, VideoFrame, codec_name};
use crate::media::clock::{Clock, Time};
use crate::media::enhancement::Composing;
use crate::media::frame_cache::{FrameCache, Keeper, Made};
use crate::media::orientation::Orientation;
use crate::media::picture::{Look, Picture};
use crate::media::raw::{Developed, Developer, ForGpu};
use crate::media::{filtering, hwaccel};

#[path = "converting.rs"]
mod converting;
#[cfg(target_os = "macos")]
#[path = "video+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "video+linux.rs"]
mod os;
#[path = "twin.rs"]
mod twin;

use converting::{Converting, Job, Keep};
use twin::{Out, PACKETS_AHEAD, Twin, most_ahead};

/// Decoded video kept ahead of the playhead, by memory.
const VIDEO_QUEUE_BYTES: usize = 32 * 1024 * 1024;
const VIDEO_QUEUE_MIN_FRAMES: usize = 3;
const VIDEO_QUEUE_MAX_FRAMES: usize = 16;
/// A scrub this far ahead of the frame decoded last, in seconds, decodes on
/// from there rather than seeking again.
const SCRUB_AHEAD: f64 = 2.0;
/// How far past the keyframe decoding starts from a frame is, in seconds,
/// for that keyframe's picture to show first while it decodes: a scrub's,
/// and a spot's along the seek bar.
pub(super) const KEYFRAME_FIRST: f64 = 0.5;
/// How far into a frame, in frames, the media's time is cut into
/// refreshes' from (`superseded`): no ratio of whole frames to refreshes
/// lines up with it.
const SLICES_FROM: f64 = 0.382;
/// Consecutive decoding errors after which a hardware decoder is replaced by
/// a software one.
const HARDWARE_ERROR_LIMIT: u32 = 8;
/// Pixels a software decoding thread is given at most, past six threads:
/// a sixth of 4K.
const PIXELS_PER_THREAD: usize = 3840 * 2160 / 6;
/// Frames waiting for their enhancement layer at most, past which the
/// oldest shows without it: more than its decoder's threads hold back.
const MOST_WAITING: usize = 12;
/// How many of the packets decoded last it knows the cost of (`Spent`):
/// seconds of them.
const SPENT_KEPT: usize = 1024;
/// The most packets noted as in the decoder, their frames not out: more
/// are those left out, made into none.
const MOST_IN_FLIGHT: usize = 64;

pub(super) struct VideoDecoder {
    pub(super) index: usize,
    /// The shape of its pixels, where its container gives it.
    aspect: Option<Rational>,
    pub(super) decoder: ffmpeg::decoder::Video,
    /// Kept to reopen the decoder in software if the hardware one fails.
    parameters: codec::Parameters,
    /// Which way up the pictures go, from the stream's display matrix.
    pub(super) orientation: Orientation,
    pub(super) time_base: f64,
    pub(super) frame_duration: f64,
    pictures: Pictures,
    decoded: frame::Video,
    /// Develops ProRes RAW's frames into pictures to show.
    developer: Developer,
    /// Whether ProRes RAW is developed on the GPU as it's drawn, where it
    /// can be, as hardware decoding is on: else on the CPU.
    develops_on_gpu: bool,
    /// Whether developing has failed, said once.
    undeveloped: bool,
    /// What ProRes RAW's frames develop into, as last reported.
    developed: Option<Developed>,
    /// The hardware the decoder decodes on, if any.
    hardware: Option<Hardware>,
    /// Keeps the packets of HEVC of more than one layer to the base layer,
    /// for the hardware decoder, which takes that alone.
    base: Option<BaseLayer>,
    /// Whether the last frame came from the hardware decoder, as last reported.
    reported: Option<bool>,
    /// Whether the last frame had alpha, as last reported.
    reported_alpha: Option<bool>,
    /// Whether a picture has come out yet, to say its size.
    sized: bool,
    /// Dolby Vision profile 7's enhancement layer, decoded beside it.
    layers: Option<Layers>,
    /// Frames to show once their enhancement layer is decoded, in order.
    waiting: VecDeque<Waiting>,
    /// Deinterlaces and deblocks frames as their block asks, a frame
    /// behind where it deinterlaces.
    filter: Filter,
    errors: u32,
    next_pts: f64,
    /// The time of the frame out of the decoder last since it was flushed.
    position: Option<f64>,
    /// In a scrub: whether the frame asked for has gone to the queue.
    pub(super) reached: bool,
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
    /// Tells the keyframes decoding can go on from after a seek, with what
    /// the decoder holds from before it.
    keyframes: Option<Keyframes>,
    /// Flushed by a seek, a hardware decoder that keeps the frames it
    /// refers to itself (VideoToolbox) still has them: it's opened again at
    /// the next keyframe, unless that one starts afresh.
    stale: bool,
    /// The number of the pick of its track it decodes
    /// (`Shared::select_track`), which the frames it keeps are of.
    pub(super) pick: u64,
    /// Where it keeps the frames it decodes, while its player's paused.
    pub(super) keeping: Option<Keeping>,
    /// How many threads it decodes on, opened again or not.
    threading: Threading,
    /// How long opening it took.
    opened_in: Duration,
    /// What decoding on from the keyframe before each packet it decoded
    /// last took.
    spent: Spent,
    /// What decoding the packet it decodes took so far.
    decoding: Duration,
    /// Woken after resting, the frames to this time are queued already:
    /// decoded on to as a seek's are, not queued again.
    pub(super) skip_to: Option<f64>,
    /// The packets given to the decoder whose frames haven't come out, by
    /// their time, with when each was given (`Time::cost_now`): those
    /// left out among them that others refer to come out too.
    in_flight: VecDeque<(f64, Instant)>,
    /// How long the last frame out took to come out after its packet went
    /// in.
    latency: Duration,
    /// Gone on to a keyframe further on (`pass_to_keyframe`), none of its
    /// frames out yet.
    passing: bool,
    /// Makes its frames decoded on the GPU into pictures on a thread of
    /// its own (`Session::converts_apart`), started for the first; `Err`
    /// where none could be had, after which they're made here, as they
    /// are once it's gone.
    apart: Option<Result<Converting, ()>>,
    /// Played faster than real time, decodes every other run of frames
    /// (`Twin`), started for the first; `Err` where none could be had, or
    /// once it's gone, after which its own decoder decodes them all.
    twin: Option<Result<Twin, ()>>,
    /// The runs given out since it last decoded alone, the last still
    /// taking packets, oldest first: their frames are queued in turn.
    /// None while it decodes alone, its frames queued as they come out.
    runs: VecDeque<Run>,
    /// Its own decoder's frames and their runs' ends, waiting for the
    /// twin's runs before them to be queued.
    held: VecDeque<Out>,
}

/// A run of frames given out, from a keyframe that closes off those
/// before it to the next (`twin`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Run {
    /// Whether the twin decodes it, not its own decoder.
    twin: bool,
    /// Whether its packets are still coming: its end isn't given.
    open: bool,
}

/// What decoding took from the keyframe before each of the packets
/// decoded last, by their time: near enough what decoding from that
/// keyframe again to show one of their frames takes, as after a seek,
/// which decodes on the way those others refer to alone.
#[derive(Default)]
struct Spent {
    /// Since the last keyframe, of the packets referred to.
    since_key: Duration,
    /// Each packet's time, and what decoding on to it took since its
    /// keyframe, the last first.
    at: VecDeque<(f64, Duration)>,
}

impl Spent {
    /// Note a packet at `time` decoded in `took`: a keyframe or not,
    /// `referred_to` by others or not.
    fn note(&mut self, time: Option<f64>, key: bool, referred_to: bool, took: Duration) {
        if key {
            self.since_key = Duration::ZERO;
        }
        let to_it = self.since_key + took;
        if key || referred_to {
            self.since_key = to_it;
        }
        if let Some(time) = time {
            self.at.push_front((time, to_it));
            self.at.truncate(SPENT_KEPT);
        }
    }

    /// What decoding on to the frame at `time` took from its keyframe:
    /// to the packet nearest it, `within` of it; none where none is.
    fn to(&self, time: f64, within: f64) -> Option<Duration> {
        self.at
            .iter()
            .filter(|(at, _)| (at - time).abs() <= within)
            .min_by(|(a, _), (b, _)| (a - time).abs().total_cmp(&(b - time).abs()))
            .map(|&(_, spent)| spent)
    }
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

/// A frame waiting for its enhancement layer, with what it shows by.
struct Waiting {
    frame: frame::Video,
    pts: f64,
    timestamp: Option<i64>,
    on_gpu: bool,
    /// A scrub's keyframe, shown first (`VideoFrame::lead`).
    lead: bool,
}

/// Makes decoded frames drawable.
struct Pictures {
    show: Show,
    /// Hardware frames copied back from the GPU.
    downloaded: frame::Video,
    /// The last frame composed of Dolby Vision's two layers.
    composed: frame::Video,
    /// How the frames before were composed, kept for the next.
    composing: Composing,
    /// Whether composing has failed, said once.
    failed: bool,
}

/// Makes frames in memory, or on the GPU on macOS, drawable.
struct Show {
    max_short_side: Option<u32>,
    scaler: Option<Scaler>,
    /// Hands frames to the GPU in the form the system draws them.
    frames: os::Frames,
}

/// The hardware a decoder decodes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::media) struct Hardware {
    pub(in crate::media) api: &'static str,
    /// Whether the decoder decodes only on it (FFmpeg's own AV1 decoder),
    /// so that its first error has it replaced, not a few.
    pub(in crate::media) only: bool,
}

/// How many threads a decoder decodes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::media) enum Threading {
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

/// Open a decoder for the stream, on the GPU when asked and possible.
pub(in crate::media) fn open_video(
    parameters: &codec::Parameters,
    hardware: bool,
) -> Result<(ffmpeg::decoder::Video, Option<Hardware>)> {
    open_video_on(parameters, hardware, Threading::Playback)
}

/// Open a decoder for the stream, on the GPU when asked and possible, on
/// as many threads as `threading` says.
fn open_video_on(
    parameters: &codec::Parameters,
    hardware: bool,
    threading: Threading,
) -> Result<(ffmpeg::decoder::Video, Option<Hardware>)> {
    let mut context = codec::context::Context::from_parameters(parameters.clone())?;
    if let Some(tag) = prores_tag(parameters) {
        ffmpeg_safe::set_codec_tag(&mut context, tag);
    }
    if parameters.id() == codec::Id::PRORES_RAW {
        // Its crop is left for developing it to make, which knows each
        // sample's color: FFmpeg crops only as far as keeps the pictures'
        // rows aligned, which ProRes RAW's left edge isn't.
        // SAFETY: the context is valid and not yet opened; whether it
        // crops is a number.
        unsafe { (*context.as_mut_ptr()).apply_cropping = 0 };
    }
    let default = ffmpeg::decoder::find(context.id())
        .ok_or_else(|| anyhow!("there is no decoder for {}", codec_name(parameters.id())))?;
    let instead = hardware.then(|| hwaccel::instead_of(&default)).flatten();
    let only = instead.is_some();
    let codec = instead.unwrap_or(default);
    // Several files decode at once, so a few threads each is plenty and
    // keeps memory down (FFmpeg's default is one per core per decoder);
    // a picture bigger than 4K takes more, up to every core, to keep up.
    // SAFETY: reading the parameters' size.
    let pixels = unsafe {
        let parameters = parameters.as_ptr();
        usize::try_from((*parameters).width).unwrap_or(0)
            * usize::try_from((*parameters).height).unwrap_or(0)
    };
    let api = if hardware {
        hwaccel::attach(&mut context, &codec)
    } else {
        None
    };
    // On the GPU, a codec whose frames stand alone takes one: a frame it
    // can't decode fails as it's given, not threads later, to be given to
    // the software decoder in its place, even at the end (as frames are
    // decoded on the GPU one at a time anyway). Any does on hardware that
    // decodes a frame at a time, whose frames threads would hold back.
    let threads = if threading == Threading::One
        || (api.is_some()
            && ((hwaccel::ONE_AT_A_TIME && threading == Threading::Playback)
                || ffmpeg_safe::Described::of(parameters.id()).intra_only))
    {
        1
    } else {
        threads(
            thread::available_parallelism().map_or(4, NonZero::get),
            pixels,
        )
    };
    // `safe` only exists with older FFmpeg versions, hence the struct update.
    #[allow(clippy::needless_update)]
    let config = codec::threading::Config {
        kind: codec::threading::Type::Frame,
        count: threads,
        ..Default::default()
    };
    context.set_threading(config);
    match (
        context.decoder().open_as(codec).and_then(|d| d.video()),
        api,
    ) {
        (Ok(decoder), _) => Ok((decoder, api.map(|api| Hardware { api, only }))),
        (Err(err), Some(api)) => {
            log::info!("{api} couldn't open this video ({err}); decoding in software");
            open_video_on(parameters, false, threading)
        }
        (Err(err), None) => Err(err).context("opening the video decoder"),
    }
}

/// A decoder for the stream of `parameters`, on the GPU when asked and
/// possible: the hardware it decodes on, and what keeps HEVC of more than
/// one layer to its base layer there, which it takes alone.
fn opened(
    parameters: &codec::Parameters,
    hardware: bool,
    threading: Threading,
) -> Result<(ffmpeg::decoder::Video, Option<Hardware>, Option<BaseLayer>)> {
    let base = hardware.then(|| BaseLayer::of(parameters)).flatten();
    let (decoder, hardware) = open_video_on(
        base.as_ref()
            .map_or(parameters, |(_, parameters)| parameters),
        hardware,
        threading,
    )?;
    let base = base.filter(|_| hardware.is_some()).map(|(base, _)| base);
    Ok((decoder, hardware, base))
}

/// A fourcc for ProRes its container gives none for (MKV), by which
/// VideoToolbox decodes it at all, and FFmpeg 4444 at its 12 bits, not
/// 10: 4444's for 4:4:4 pictures, 422 HQ's for 4:2:2, each decoding the
/// others of its kind.
fn prores_tag(parameters: &codec::Parameters) -> Option<u32> {
    if parameters.id() != codec::Id::PRORES || ffmpeg_safe::codec_tag(parameters) != 0 {
        return None;
    }
    let fourcc = match ffmpeg_safe::chroma_shift(parameters)? {
        0 => b"ap4h",
        1 => b"apch",
        _ => return None,
    };
    Some(u32::from_le_bytes(*fourcc))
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
    pub(super) fn new(
        stream: &StreamInfo,
        max_short_side: Option<u32>,
        hardware: bool,
    ) -> Result<Self> {
        Self::timed(stream, max_short_side, hardware, &Time::System)
    }

    /// A player's, what decoding costs read from `time`, the player's
    /// (`Time::cost_now`).
    pub(super) fn timed(
        stream: &StreamInfo,
        max_short_side: Option<u32>,
        hardware: bool,
        time: &Time,
    ) -> Result<Self> {
        Self::on(stream, max_short_side, hardware, Threading::Playback, time)
    }

    /// One decoding on as many threads as `threading` says, opened again
    /// on as many, what opening it costs read from `time`.
    pub(super) fn on(
        stream: &StreamInfo,
        max_short_side: Option<u32>,
        hardware: bool,
        threading: Threading,
        time: &Time,
    ) -> Result<Self> {
        let opening = time.cost_now();
        let parameters = stream.parameters.clone();
        let develops_on_gpu = hardware;
        let (decoder, hardware, base) = opened(&parameters, hardware, threading)?;
        if decoder.width() == 0 || decoder.height() == 0 {
            bail!("video stream has no dimensions");
        }
        let frame_duration = stream.frame_rate.map_or(1.0 / 25.0, |fps| 1.0 / fps);
        Ok(Self {
            index: stream.index,
            aspect: stream.aspect,
            decoder,
            orientation: Orientation::of(&parameters),
            keyframes: Keyframes::of(&parameters),
            parameters,
            time_base: f64::from(stream.time_base),
            frame_duration,
            pictures: Pictures::new(max_short_side),
            decoded: frame::Video::empty(),
            developer: Developer::default(),
            develops_on_gpu,
            undeveloped: false,
            developed: None,
            hardware,
            base,
            reported: None,
            reported_alpha: None,
            sized: false,
            layers: None,
            waiting: VecDeque::new(),
            filter: Filter::new(Filters::default(), frame_duration),
            errors: 0,
            next_pts: 0.0,
            position: None,
            reached: false,
            short: None,
            made_to: None,
            ending: false,
            finished: false,
            start: Start::Keyframe,
            stale: false,
            pick: 0,
            keeping: None,
            threading,
            opened_in: time.cost_now().saturating_duration_since(opening),
            spent: Spent::default(),
            decoding: Duration::ZERO,
            skip_to: None,
            in_flight: VecDeque::new(),
            latency: Duration::ZERO,
            passing: false,
            apart: None,
            twin: None,
            runs: VecDeque::new(),
            held: VecDeque::new(),
        })
    }

    /// What showing the frame at `time` again takes, opened again, as
    /// after resting: opening it and decoding on to it from the keyframe
    /// before it, as it last did. Not known where it's decoded no frame
    /// near it lately.
    pub(super) fn wake_cost(&self, time: f64) -> Option<Duration> {
        let spent = self.spent.to(time, self.frame_duration)?;
        Some(self.opened_in + spent)
    }

    /// Whether it keeps the frames it decodes now: its player's paused.
    fn keeps(&self) -> bool {
        self.keeping.as_ref().is_some_and(|k| k.cache.takes())
    }

    /// How many threads it decodes on.
    #[cfg(test)]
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
        self.layers.is_some()
    }

    /// Decode Dolby Vision profile 7's enhancement layer with it, if
    /// `stream` has one among `streams`.
    pub(super) fn with_layers(mut self, stream: &StreamInfo, streams: &[StreamInfo]) -> Self {
        let streams: Vec<_> = streams.iter().map(StreamInfo::as_layer).collect();
        self.layers = Layers::of(stream.as_layer(), self.frame_duration, &streams);
        if self.layers.is_some()
            && self.hardware.is_some()
            && hwaccel::ONE_AT_A_TIME
            && self.threading == Threading::Playback
        {
            self.threading = Threading::Layered;
            self.reopen();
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
        self.layers.as_ref()?.stream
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
    /// that one starts afresh: flushed, it would make frames after one
    /// that doesn't, an open GOP's, of pictures from before the seek.
    pub(super) fn reset(&mut self) {
        self.decoder.flush();
        self.stale = self.hardware.is_some() && hwaccel::KEEPS_REFERENCES;
        if let Some(layers) = &mut self.layers {
            layers.reset();
        }
        self.waiting.clear();
        self.filter.reset();
        self.ending = false;
        self.finished = false;
        self.position = None;
        self.short = None;
        self.made_to = None;
        self.start = Start::Keyframe;
        self.skip_to = None;
        self.in_flight.clear();
        self.passing = false;
        self.runs.clear();
        self.held.clear();
        if let Some(Ok(twin)) = &self.twin {
            twin.let_go();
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
        self.latency
    }

    /// Note a frame out at `pts`: what it took to come out, by the
    /// player's `time` (`Time::cost_now`), and that those before it, left
    /// out, never will.
    fn came_out(&mut self, pts: f64, time: &Time) {
        self.passing = false;
        let half = self.frame_duration / 2.0;
        if let Some(&(_, given)) =
            (self.in_flight.iter()).find(|&&(time, _)| (time - pts).abs() < half)
        {
            self.latency = time.cost_now().saturating_duration_since(given);
        }
        self.in_flight.retain(|&(time, _)| time >= pts + half);
    }

    /// At the first keyframe after a seek, `packet`: the decoder flushed
    /// is kept if it starts afresh, else opened again, on the GPU still,
    /// to hold nothing from before the seek.
    fn refresh(&mut self, packet: &Packet) {
        self.stale = false;
        let afresh = (self.keyframes.as_ref())
            .zip(packet.data())
            .is_some_and(|(keyframes, data)| keyframes.starts_afresh(data));
        if !afresh {
            self.reopen();
        }
    }

    /// Open the decoder again, on the GPU if it can; kept as it was if it
    /// can't be.
    fn reopen(&mut self) {
        match opened(&self.parameters, true, self.threading) {
            Ok((decoder, hardware, base)) => {
                self.decoder = decoder;
                self.hardware = hardware;
                self.base = base;
            }
            Err(err) => log::warn!("opening the video decoder again: {err:#}"),
        }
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
    }

    /// Decode `packet`, noting what decoding it took (`wake_cost`): not
    /// making its frames into pictures, which a seek doesn't for those
    /// before where it goes.
    pub(super) fn decode(&mut self, packet: &Packet, session: &Session) {
        self.decoding = Duration::ZERO;
        // What the twin's decoding took isn't known here.
        if self.decode_packet(packet, session) {
            return;
        }
        let own = packet.stream() == self.index;
        let time = (packet_time(packet, self.time_base))
            .filter(|_| own)
            .map(|time| time - session.start_offset());
        let referred_to = (self.keyframes.as_ref())
            .zip(packet.data())
            .is_none_or(|(keyframes, data)| keyframes.referred_to(data));
        let key = own && packet.is_key();
        self.spent
            .note(time, key, own && referred_to, self.decoding);
    }

    /// Whether it's given to the twin.
    fn decode_packet(&mut self, packet: &Packet, session: &Session) -> bool {
        if packet.stream() != self.index {
            // The enhancement layer's own stream.
            if let Some(layers) = &mut self.layers {
                layers.decode(packet);
            }
            self.release(session);
            return false;
        }
        #[cfg(test)]
        let slowed = session.shared.slowed();
        // Its enhancement layer first, for its frames to be there.
        if let Some(layers) = &mut self.layers
            && layers.stream.is_none()
        {
            layers.decode(packet);
        }
        if self.leads(packet) {
            #[cfg(test)]
            session.shared.take(slowed);
            self.release(session);
            return false;
        }
        if packet.is_key()
            && (self.keyframes.as_ref())
                .zip(packet.data())
                .is_some_and(|(keyframes, data)| keyframes.closes(data))
        {
            self.next_run(session);
        }
        let apart = self.runs.back().is_some_and(|run| run.twin);
        // A decode a test slowed costs what it was slowed by, however far
        // the test steps the player's time meanwhile: its frame comes out
        // as much later as the time it took.
        #[cfg(test)]
        let slowed_from = (!apart).then(|| {
            let started = session.shared.time().cost_now();
            session.shared.take(slowed);
            started
        });
        #[cfg(test)]
        if slowed_from.is_some() {
            self.decoding += slowed;
        }
        if self.stale && packet.is_key() {
            self.refresh(packet);
        }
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
            if self.in_flight.len() >= MOST_IN_FLIGHT {
                self.in_flight.pop_front();
            }
            let given = session.shared.time().cost_now();
            #[cfg(test)]
            let given = slowed_from.unwrap_or(given);
            self.in_flight.push_back((time, given));
        }
        if apart {
            self.give_twin(twin::Job::Packet {
                packet: packet.clone(),
                left_out,
            });
            return true;
        }
        self.decoder.skip_frame(if left_out {
            Discard::NonReference
        } else {
            Discard::Default
        });
        if let Err(err) = self.send(packet, session.shared.time()) {
            log::debug!("video decode error: {err}");
            // The decoder in its place starts with the packet this one
            // failed on: the first one decoded, when the GPU can't.
            if self.failed(session) {
                self.decoder.skip_frame(if left_out {
                    Discard::NonReference
                } else {
                    Discard::Default
                });
                if let Err(err) = self.send(packet, session.shared.time()) {
                    log::debug!("video decode error: {err}");
                }
            }
        }
        self.drain(session);
        false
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

    /// Give the decoder `packet`, or its base layer alone where it takes
    /// only that, what it takes read from `time`, the player's.
    fn send(&mut self, packet: &Packet, time: &Time) -> Result<(), ffmpeg::Error> {
        let started = time.cost_now();
        let sent = match self.base.as_ref().and_then(|base| base.packet(packet)) {
            // None of it is the base layer's: an empty packet would be an
            // error, or the end.
            Some(base) if base.size() == 0 => Ok(()),
            Some(base) => self.decoder.send_packet(&base),
            None => self.decoder.send_packet(packet),
        };
        self.decoding += time.cost_now().saturating_duration_since(started);
        sent
    }

    /// The packets ended: take what the decoder holds, as the frames
    /// queued have room for it, again till it's all out, then finished;
    /// the last frame shown where a seek's past where it starts.
    pub(super) fn finish(&mut self, session: &Session) {
        if !self.ending {
            if self.runs.back().is_some_and(|run| run.twin && run.open) {
                self.give_twin(twin::Job::End);
                self.close_run();
            }
            let _ = self.decoder.send_eof();
            self.ending = true;
        }
        if !self.drain(session) {
            return;
        }
        // The last run's frames all out, it ends; then every run's frames
        // are queued, in turn, before what follows.
        if self.runs.back().is_some_and(|run| !run.twin && run.open) {
            self.close_run();
            self.held.push_back(Out::Ended);
        }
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
        if let Some(layers) = &mut self.layers {
            layers.finish();
        }
        self.release(session);
        self.converted();
        self.finished = true;
        session.shared.set_video_ended(session.serial);
    }

    /// Count a decoding error. A hardware decoder that keeps failing (a driver
    /// that accepts a stream it can't actually decode) is swapped for a
    /// software one, which picks up again at the next keyframe; one that
    /// only decodes on the GPU, or one of a codec whose frames stand alone,
    /// none missing what it's made from, at once. Says whether it was
    /// swapped.
    fn failed(&mut self, session: &Session) -> bool {
        let Some(Hardware { api, only }) = self.hardware else {
            return false;
        };
        self.errors += 1;
        let at_once = only || ffmpeg_safe::Described::of(self.parameters.id()).intra_only;
        if !at_once && self.errors < HARDWARE_ERROR_LIMIT {
            return false;
        }
        if at_once {
            log::info!(
                "{}: {api} can't decode this video; decoding in software",
                session.name
            );
        } else {
            log::warn!(
                "{}: {api} keeps failing on this video; decoding in software",
                session.name
            );
        }
        match open_video_on(&self.parameters, false, self.threading) {
            Ok((decoder, _)) => {
                self.decoder = decoder;
                self.hardware = None;
                self.base = None;
                self.errors = 0;
                true
            }
            Err(err) => {
                log::warn!("{}: {err:#}", session.name);
                false
            }
        }
    }

    /// Note in the media info whether frames come from the GPU.
    fn report(&mut self, hardware: bool, session: &Session) {
        if self.reported == Some(hardware) {
            return;
        }
        self.reported = Some(hardware);
        let api = self.hardware.map(|hardware| hardware.api);
        let shown = api.filter(|_| hardware);
        match (shown, api) {
            (Some(api), _) => log::info!("{}: decoding video with {api}", session.name),
            (None, Some(api)) => log::info!(
                "{}: {api} can't decode this video; decoding in software",
                session.name
            ),
            (None, None) => {}
        }
        session.shared.update_info(|info| info.hardware = shown);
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
                .update_info(|info| info.video_size = Some(size));
        }
    }

    /// Say what ProRes RAW's frames develop into, as it changes.
    fn report_developed(&mut self, developed: Option<Developed>, session: &Session) {
        let Some(developed) = developed else {
            return;
        };
        if self.developed.replace(developed) != Some(developed) {
            session.shared.update_info(|info| {
                if let Some(video) = &mut info.video_details {
                    video.develop_into(developed);
                }
            });
        }
    }

    /// Say whether the video's frames have alpha, as they change.
    fn report_alpha(&mut self, alpha: bool, session: &Session) {
        if self.reported_alpha.replace(alpha) != Some(alpha) {
            session.shared.update_info(|info| info.alpha = alpha);
        }
    }

    /// Take the frames the decoder has: whether that's all it has now, or
    /// all at the end, as against waiting for room.
    fn drain(&mut self, session: &Session) -> bool {
        loop {
            if self.ending && self.queued(session.shared) >= self.max_queued_frames() {
                return false;
            }
            match self.decoder.receive_frame(&mut self.decoded) {
                Ok(()) => {}
                Err(ffmpeg::Error::Eof) => return true,
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::util::error::EAGAIN => {
                    return true;
                }
                Err(err) => {
                    log::debug!("video decode error: {err}");
                    self.failed(session);
                    return true;
                }
            }
            self.errors = 0;
            // Its run's frames wait for the twin's before them.
            if !self.runs.is_empty() {
                let frame = std::mem::replace(&mut self.decoded, frame::Video::empty());
                self.held.push_back(Out::Frame(frame));
                continue;
            }
            self.took(session);
        }
    }

    /// Show the frame decoded, as it comes out, unless it's passed over.
    fn took(&mut self, session: &Session) {
        set_aspect(&mut self.decoded, self.aspect);
        set_colors(&mut self.decoded, Colors::of_parameters(&self.parameters));
        let on_gpu = hwaccel::is_hardware_frame(&self.decoded);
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
        self.show_decoded(pts, timestamp, after, lead, session);
    }

    /// Show the frame decoded, at `pts`, after the one at `after`: a
    /// scrub's keyframe shown first, a `lead`.
    fn show_decoded(
        &mut self,
        pts: f64,
        timestamp: Option<i64>,
        after: Option<f64>,
        lead: bool,
        session: &Session,
    ) {
        let on_gpu = hwaccel::is_hardware_frame(&self.decoded);
        // ProRes RAW is developed once it's to be shown: on the GPU as
        // it's drawn, where it can be, its mosaic handed over as it is,
        // else on the CPU, its pictures in memory then.
        let for_gpu = (self.develops_on_gpu && self.pictures.show.frames.develops_raw())
            .then(|| ForGpu::of(&self.decoded))
            .flatten();
        let developed = match &for_gpu {
            Some(raw) => Ok(Some(raw.developed)),
            None => self.developer.develop(&mut self.decoded),
        };
        let (on_gpu, raw) = match developed {
            Ok(developed) => {
                self.report_developed(developed, session);
                (on_gpu && developed.is_none(), developed.is_some())
            }
            Err(err) => {
                if !std::mem::replace(&mut self.undeveloped, true) {
                    log::warn!("{}: {err:#}", session.name);
                }
                return;
            }
        };
        let size = for_gpu.map_or((self.decoded.width(), self.decoded.height()), |raw| {
            raw.size
        });
        self.report_size(size, session);
        // ProRes RAW, and Dolby Vision's two layers, are shown as they
        // are.
        let filters = filtering::asked();
        self.filter.set(filters);
        if filters.any() && !raw && self.layers.is_none() {
            let made = self.filtered(pts, session.scrub);
            self.show_filtered(made, lead, session);
        } else if self.layers.is_some()
            && let Some(frame) = reference(&self.decoded)
        {
            self.waiting.push_back(Waiting {
                frame,
                pts,
                timestamp,
                on_gpu,
                lead,
            });
            self.release(session);
        } else {
            let look = Look::now();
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
            if let Some(picture) = self.pictures.picture(&self.decoded, on_gpu, session) {
                self.keep(pts, timestamp, &picture, after, look, session);
                self.queue(
                    VideoFrame {
                        pts,
                        timestamp,
                        serial: session.serial,
                        picture,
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
        let max_short_side = self.pictures.show.max_short_side;
        let apart = self.apart.get_or_insert_with(|| {
            Converting::spawn(session.shared.clone(), session.name, max_short_side).ok_or(())
        });
        apart.as_ref().ok()
    }

    /// Whether it decodes every other run of frames on a second decoder
    /// now (`Twin`): played faster than real time, on hardware that
    /// decodes a frame at a time, a single layer, not scrubbing, and that
    /// decoder not gone.
    fn twins_now(&self, session: &Session) -> bool {
        hwaccel::ONE_AT_A_TIME
            && self.hardware.is_some()
            && self.threading == Threading::Playback
            && self.layers.is_none()
            && !session.scrub
            && session.shared.clock().runs_fast()
            && !matches!(self.twin, Some(Err(())))
    }

    /// Whether its second decoder is there to decode a run, started for
    /// the first.
    fn twin_ready(&mut self, session: &Session) -> bool {
        let parameters = &self.parameters;
        let twin = self.twin.get_or_insert_with(|| {
            let most = most_ahead(parameters);
            Twin::spawn(
                parameters.clone(),
                session.shared.clone(),
                session.name,
                most,
            )
            .ok_or(())
        });
        match twin {
            Ok(twin) if twin.gone() => {
                self.twin = Some(Err(()));
                false
            }
            Ok(_) => true,
            Err(()) => false,
        }
    }

    /// At a keyframe that closes off those before it, a run starts: the
    /// twin's where its own decoder had the one before and two decoders
    /// are wanted, else its own's, the run before ended where it was the
    /// other's.
    fn next_run(&mut self, session: &Session) {
        let twins = self.twins_now(session);
        match self.runs.back().copied() {
            None if twins && self.twin_ready(session) => {
                self.end_own_run(session);
                self.runs.push_back(Run {
                    twin: true,
                    open: true,
                });
            }
            Some(Run { twin: true, .. }) => {
                self.give_twin(twin::Job::End);
                self.close_run();
                self.runs.push_back(Run {
                    twin: false,
                    open: true,
                });
            }
            Some(Run { twin: false, .. }) if twins && self.twin_ready(session) => {
                self.end_own_run(session);
                self.runs.push_back(Run {
                    twin: true,
                    open: true,
                });
            }
            None => self.let_twin_go(session),
            // Its own run goes on.
            Some(_) => {}
        }
    }

    /// Decoding alone where two decoders aren't wanted, let go of the
    /// twin, and its decoder: started again for the next run they are.
    fn let_twin_go(&mut self, session: &Session) {
        if matches!(self.twin, Some(Ok(_))) && !self.twins_now(session) {
            self.twin = None;
        }
    }

    /// The run given out last takes no more packets.
    fn close_run(&mut self) {
        if let Some(run) = self.runs.back_mut() {
            run.open = false;
        }
    }

    /// End its own decoder's run, the twin to decode the next: the frames
    /// it holds of it come out, behind the twin's runs before them, if
    /// any; and it's ready for its next, from a keyframe that closes off
    /// those before it.
    fn end_own_run(&mut self, session: &Session) {
        let _ = self.decoder.send_eof();
        self.drain(session);
        self.decoder.flush();
        if !self.runs.is_empty() {
            self.close_run();
            self.held.push_back(Out::Ended);
        }
    }

    /// Give the twin `job`; where it's gone, its own decoder decodes every
    /// run from the next on.
    fn give_twin(&mut self, job: twin::Job) {
        if !matches!(&self.twin, Some(Ok(twin)) if twin.give(job)) {
            self.twin = Some(Err(()));
        }
    }

    /// Queue the frames of the runs given out, a run's after the one's
    /// before, as the frames queued have room: whether any went, or a run
    /// ended. Its own run alone left, none of it held, it decodes alone
    /// again. A run of a twin that's gone ends with the frames it had out.
    pub(super) fn pump(&mut self, session: &Session) -> bool {
        let mut any = false;
        while let Some(&run) = self.runs.front() {
            if !run.twin && run.open && self.runs.len() == 1 && self.held.is_empty() {
                self.runs.clear();
                self.let_twin_go(session);
                break;
            }
            if self.queued(session.shared) >= self.max_queued_frames() {
                break;
            }
            let out = if run.twin {
                match &self.twin {
                    Some(Ok(twin)) => twin.take().or_else(|| twin.gone().then_some(Out::Ended)),
                    _ => Some(Out::Ended),
                }
            } else {
                self.held.pop_front()
            };
            match out {
                Some(Out::Frame(frame)) => {
                    self.decoded = frame;
                    self.took(session);
                }
                Some(Out::Ended) => {
                    self.runs.pop_front();
                }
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
        match self.runs.back() {
            Some(run) if run.twin => match &self.twin {
                Some(Ok(twin)) => twin.waiting() < PACKETS_AHEAD,
                // Gone, what it's given is passed over.
                _ => true,
            },
            Some(_) if self.runs.len() > 1 => {
                let held = (self.held.iter())
                    .filter(|out| matches!(out, Out::Frame(_)))
                    .count();
                let most = match &self.twin {
                    Some(Ok(twin)) => twin.most_ahead(),
                    _ => usize::MAX,
                };
                held < most
            }
            _ => self.queued(shared) < self.max_queued_frames(),
        }
    }

    /// Whether every frame of the packets given is queued, or passed
    /// over, as far as its decoders let them out: none held, and the
    /// twin's all taken.
    pub(super) fn all_out(&self) -> bool {
        self.held.is_empty()
            && match &self.twin {
                Some(Ok(twin)) => !self.runs.iter().any(|run| run.twin) || twin.idle(),
                _ => true,
            }
    }

    /// Whether it decodes on the GPU, for tests.
    #[cfg(test)]
    pub(super) fn on_hardware(&self) -> bool {
        self.hardware.is_some()
    }

    /// What a test sees of the thread its pictures are made on apart, from
    /// another thread, once there's one.
    #[cfg(test)]
    pub(super) fn converting_watch(&self) -> Option<converting::Watch> {
        match &self.apart {
            Some(Ok(converting)) => Some(converting.watch()),
            _ => None,
        }
    }

    /// What a test sees of its second decoder from another thread, once
    /// there's one.
    #[cfg(test)]
    pub(super) fn twin_watch(&self) -> Option<twin::Watch> {
        match &self.twin {
            Some(Ok(twin)) => Some(twin.watch()),
            _ => None,
        }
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

    /// Give a grey frame at `pts` to be made apart, as one decoded on the
    /// GPU is (`apart`), for tests.
    #[cfg(test)]
    pub(super) fn make_apart(&mut self, pts: f64, session: &Session) {
        let converting = self.apart(session).expect("converting apart");
        assert!(converting.convert(Job::grey(pts, session.serial)));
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
        } else if (session.seek_target).is_some_and(|target| pts + self.frame_duration <= target) {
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
            && self.layers.is_none()
            && !filtering::asked().any()
            && let Some(refresh) = session.shared.refresh()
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

    /// Show the frames `made` by filtering, each at its own time, a
    /// field's halfway to the frame after it's from; a scrub's keyframe
    /// shown first, a `lead`.
    fn show_filtered(&mut self, made: Vec<Filtered>, lead: bool, session: &Session) {
        for filtered in made {
            let frame = &filtered.frame;
            let on_gpu = hwaccel::is_hardware_frame(frame);
            if let Some(picture) = self.pictures.picture(frame, on_gpu, session) {
                self.queue(
                    VideoFrame {
                        pts: filtered.time,
                        timestamp: frame.timestamp(),
                        serial: session.serial,
                        picture,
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
        while let Some(front) = self.waiting.front() {
            let found = match (&mut self.layers, front.timestamp) {
                (Some(layers), Some(timestamp)) => layers.take(timestamp),
                _ => Found::Missing,
            };
            let enhancement = match found {
                Found::Later if !session.scrub && self.waiting.len() < MOST_WAITING => break,
                Found::Frame(frame) => Some(frame),
                Found::Later | Found::Missing => None,
            };
            let Some(waiting) = self.waiting.pop_front() else {
                break;
            };
            let (frame, on_gpu) = (&waiting.frame, waiting.on_gpu);
            let picture = enhancement
                .and_then(|layer| self.pictures.composed(frame, on_gpu, &layer, session))
                .or_else(|| self.pictures.picture(frame, on_gpu, session));
            if let Some(picture) = picture {
                self.queue(
                    VideoFrame {
                        pts: waiting.pts,
                        timestamp: waiting.timestamp,
                        serial: session.serial,
                        picture,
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
            keeper: keeping.keeper.unwrap_or_else(|| Keeper {
                seek: session.serial,
                around: session.shared.clock().now(),
            }),
            duration: self.frame_duration,
            after,
        })
    }

    /// Decode a single picture, used for embedded cover art.
    pub(super) fn decode_still(&mut self, packet: &Packet) -> Option<Arc<RenderImage>> {
        self.decoder.send_packet(packet).ok()?;
        let _ = self.decoder.send_eof();
        self.decoder.receive_frame(&mut self.decoded).ok()?;
        let show = &mut self.pictures.show;
        convert(&mut show.scaler, show.max_short_side, &self.decoded)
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
/// decoded behind the clock, each refresh shows the frame out last.
fn superseded(pts: f64, duration: f64, clock: &Clock, refresh: f64) -> bool {
    let media = clock.rate() * refresh;
    if !clock.runs_fast() || !media.is_finite() || pts < clock.now() {
        return false;
    }
    let slice = |time: f64| ((time + SLICES_FROM * duration) / media).floor();
    slice(pts) == slice(pts + duration)
}

/// Another reference to `frame`'s pictures, which aren't copied.
fn reference(frame: &frame::Video) -> Option<frame::Video> {
    let mut copy = frame::Video::empty();
    // SAFETY: both frames are valid, and the new one is blank.
    let referenced = unsafe { ffi::av_frame_ref(copy.as_mut_ptr(), frame.as_ptr()) };
    (referenced >= 0).then_some(copy)
}

impl Pictures {
    /// Making pictures no more than `max_short_side` short.
    fn new(max_short_side: Option<u32>) -> Self {
        Self {
            show: Show {
                max_short_side,
                scaler: None,
                frames: os::Frames::default(),
            },
            downloaded: frame::Video::empty(),
            composed: frame::Video::empty(),
            composing: Composing::default(),
            failed: false,
        }
    }

    /// Make a decoded frame drawable. One with alpha is copied back from
    /// the GPU, as the surfaces drawn from there have none.
    fn picture(
        &mut self,
        frame: &frame::Video,
        on_gpu: bool,
        session: &Session,
    ) -> Option<Picture> {
        #[cfg(test)]
        session.shared.take(session.shared.slowed_converting());
        let show = &mut self.show;
        if on_gpu
            && !ffmpeg_safe::has_alpha(frame)
            && let Some(frame) = show.frames.on_gpu(frame, show.max_short_side, session)
        {
            return Some(Picture::Frame(frame));
        }
        // Frames left on the GPU are copied back to draw.
        let frame = if on_gpu {
            if let Err(err) = hwaccel::download(frame, &mut self.downloaded) {
                log::warn!("{err:#}");
                return None;
            }
            &self.downloaded
        } else {
            frame
        };
        self.show.in_memory(frame, session)
    }

    /// Make a picture of Dolby Vision's two layers composed; `None` if they
    /// don't compose.
    fn composed(
        &mut self,
        base: &frame::Video,
        on_gpu: bool,
        enhancement: &frame::Video,
        session: &Session,
    ) -> Option<Picture> {
        let base = if on_gpu {
            hwaccel::download(base, &mut self.downloaded)
                .inspect_err(|err| log::warn!("{err:#}"))
                .ok()?;
            &self.downloaded
        } else {
            base
        };
        // The RPU comes with the base layer in one track, with the
        // enhancement layer in two.
        let composer = match self.composing.of(base) {
            Some(composer) => composer,
            None => self.composing.of(enhancement)?,
        };
        if let Err(err) = composer.compose(base, enhancement, &mut self.composed) {
            if !std::mem::replace(&mut self.failed, true) {
                log::warn!("{}: {err:#}; showing the base layer", session.name);
            }
            return None;
        }
        self.show.in_memory(&self.composed, session)
    }
}

impl Show {
    /// Make a frame in memory drawable: one with alpha as BGRA, which
    /// keeps it, where the GPU's forms don't.
    fn in_memory(&mut self, frame: &frame::Video, session: &Session) -> Option<Picture> {
        if !ffmpeg_safe::has_alpha(frame)
            && let Some(frame) = self.frames.in_memory(frame, self.max_short_side, session)
        {
            return Some(Picture::Frame(frame));
        }
        // ProRes RAW's mosaic the GPU failed to take; the next is
        // developed on the CPU.
        if frame.format() == Pixel::BAYER_RGGB16LE {
            return None;
        }
        convert(&mut self.scaler, self.max_short_side, frame)
            .inspect_err(|err| log::warn!("video conversion failed: {err:#}"))
            .ok()
            .map(Picture::Image)
    }
}

#[cfg(test)]
#[path = "tests/video.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/video_samples.rs"]
mod samples;
