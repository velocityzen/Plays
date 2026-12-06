//! Demuxing and decoding for one file or stream.
//!
//! Each player gets two threads. The demux thread reads compressed packets
//! ahead into one queue per stream: about a second for files, and up to
//! `STREAM_READ_AHEAD` for network streams so a slow or bursty connection
//! doesn't stall playback. The decode thread turns those packets into a small
//! queue of display-ready video frames and keeps the player's audio source
//! topped up with resampled stereo `f32`. Frames are BGRA images, except on
//! macOS with hardware decoding, where they stay on the GPU (`videotoolbox`),
//! and on Linux, where most are handed over as their Y'CbCr planes for the
//! GPU to convert (`yuv`). HDR frames that become images are tone mapped for
//! an SDR screen (`hdr`), Dolby Vision ones reshaped first (`dovi`).
//! Subtitles are decoded into cues as soon as they are read (`subtitles`),
//! or, from a subtitle file beside the video, a little ahead of the playhead
//! (`external`). The other subtitle tracks' packets are kept for a few
//! seconds, so one picked shows without a seek that would drop the frames
//! queued. Cover art in a file's tags shows for sound, an MP4's that FFmpeg
//! passes over read here (`cover_tag`); for sound with none, a cover file
//! beside it does (`cover_file`).
//! It only decodes while an output queue has room, so memory stays bounded
//! however much is read ahead. One video, one audio and one subtitle track
//! play at a time; another can be picked while playing.

mod audio;
mod base_layer;
mod captions;
mod convert;
mod cover_file;
mod cover_tag;
mod demux;
pub(super) mod fetch;
mod hls;
pub(super) mod layers;
mod shared;
mod timeshift;
mod video;

use std::any::Any;
use std::ffi::CStr;
use std::fmt::Display;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use ffmpeg::format::stream::Disposition;
use ffmpeg::{Rational, codec, media};
use ffmpeg_next as ffmpeg;
use parking_lot::{Condvar, Mutex};
use subtitles::bitmap::vobsub;
use subtitles::captions::{Cea708, Kind};
use subtitles::{Cue, Fonts};

pub(crate) use convert::output_size;
pub(super) use convert::{convert_pixels, set_aspect, set_colors, set_colorspace};
#[cfg(test)]
pub use demux::PANICS_IN_DEMUX;
pub use shared::{Shared, VideoFrame};
pub(super) use video::open_video;

use super::chapters::Chapter;
use super::details::{AudioDetails, ContainerDetails, VideoDetails};
use super::external::{self, Reading, SubtitleFile};
use super::orientation::Orientation;
use super::picking::{Showing, Wanted};
use super::picture::SharedTone;
use super::source::Source;
use super::subtitles::SubtitleDecoder;
use super::tracks::{Track, TrackKind};
use audio::AudioDecoder;
use captions::VideoCaptions;
use demux::{
    Demuxer, FILE_READ_AHEAD, Feed, Next, Opened, PacketQueue, Packets, STREAM_READ_AHEAD,
    StopOnDrop, demux, packet_time,
};
use ffmpeg_safe::DolbyVision;
use video::VideoDecoder;

/// How far ahead of the playhead a subtitle file is decoded.
const SUBTITLE_FILE_AHEAD: f64 = 2.0;
/// How long the decode thread waits, at most, with nothing to do. What it
/// waits for rings it awake sooner; only time brings a subtitle file's
/// next cues within reach, and they are decoded seconds early.
const IDLE_WAIT: Duration = Duration::from_millis(250);
/// How often waiting for the subtitle files beside a file checks it's
/// still open: a share that's stopped answering may keep them for ever.
const SUBTITLE_FILES_WAIT: Duration = Duration::from_millis(50);
const AV_TIME_BASE: f64 = 1_000_000.0;
const NO_PTS: i64 = i64::MIN;

pub enum Command {
    Seek {
        time: f64,
        serial: u64,
        mode: SeekMode,
    },
    /// Play another track (by stream index), or no subtitles. An audio or
    /// video track's packets are read from wherever the demuxer is, so a
    /// seek to the playhead should follow; subtitles start with the packets
    /// kept of them.
    Select {
        kind: TrackKind,
        index: Option<usize>,
        /// Its number, as `Shared::select_track` gave it.
        pick: u64,
    },
    /// Show the subtitles playing's forced events alone, or all of them:
    /// they start again with the packets kept of them.
    Forced {
        alone: bool,
        /// Its number, as `Shared::select_forced` gave it.
        pick: u64,
    },
    Stop,
}

#[derive(Clone, Debug, Default)]
pub struct MediaInfo {
    pub duration: Option<f64>,
    /// A network stream without an end.
    pub live: bool,
    /// A live stream that seeks within what its server keeps of it: HLS.
    pub seeks_back: bool,
    pub has_video: bool,
    pub has_audio: bool,
    /// Display size of the video, after aspect-ratio correction and any cap,
    /// before it's turned to `orientation`.
    pub video_size: Option<(u32, u32)>,
    /// Which way up the video goes, as the file says.
    pub orientation: Orientation,
    pub frame_rate: Option<f64>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    /// The hardware decoding API in use, once frames come out of it.
    pub hardware: Option<&'static str>,
    /// Whether the video's pictures say how opaque each pixel is, once
    /// frames come out: ProRes 4444's alpha, say.
    pub alpha: bool,
    pub title: Option<String>,
    /// Who made it, as its tags say; for a song, the album it's on, and
    /// whose album that is.
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    /// Every track that can be played, in the file's order, then the
    /// subtitle files beside it.
    pub tracks: Vec<Track>,
    /// The tracks playing, by stream index.
    pub video_track: Option<usize>,
    pub audio_track: Option<usize>,
    pub subtitle_track: Option<usize>,
    /// Whether the subtitles playing show their forced events alone.
    pub forced_subtitles: bool,
    /// The file's format and the streams playing, as it has them.
    pub container: ContainerDetails,
    pub video_details: Option<VideoDetails>,
    pub audio_details: Option<AudioDetails>,
    /// The file's parts, in order, as its chapters say.
    pub chapters: Vec<Chapter>,
}

impl MediaInfo {
    /// The video's display size, turned as the file says.
    pub fn upright_size(&self) -> Option<(u32, u32)> {
        let (width, height) = self.video_size?;
        Some(if self.orientation.sideways() {
            (height, width)
        } else {
            (width, height)
        })
    }

    pub fn selected(&self, kind: TrackKind) -> Option<usize> {
        match kind {
            TrackKind::Video => self.video_track,
            TrackKind::Audio => self.audio_track,
            TrackKind::Subtitle => self.subtitle_track,
        }
    }

    /// Say track `index` plays for `kind`: for subtitles another track
    /// whole.
    pub fn select(&mut self, kind: TrackKind, index: Option<usize>) {
        match kind {
            TrackKind::Video => self.video_track = index,
            TrackKind::Audio => self.audio_track = index,
            TrackKind::Subtitle => {
                self.forced_subtitles &= self.subtitle_track == index;
                self.subtitle_track = index;
            }
        }
    }

    pub fn tracks(&self, kind: TrackKind) -> impl Iterator<Item = &Track> {
        self.tracks.iter().filter(move |track| track.kind == kind)
    }
}

#[derive(Clone, Copy)]
pub struct DecodeOptions {
    /// Cap on the shorter side of decoded video, in pixels.
    pub max_short_side: Option<u32>,
    /// Decode video on the GPU when possible.
    pub hardware: bool,
    /// How much of a live stream but HLS is recorded to seek back in, in
    /// bytes: none, it isn't.
    pub live_recording: u64,
}

/// Decode `source` on a thread of its own, converting its pictures as its
/// block's `tone` says.
pub fn spawn(
    source: Source,
    shared: Arc<Shared>,
    options: DecodeOptions,
    wanted: Wanted,
    commands: Receiver<Command>,
    tone: SharedTone,
) {
    let name = source.name();
    let told = shared.clone();
    let spawned = thread::Builder::new()
        .name(format!("decode {name}"))
        .spawn(move || {
            tone.follow();
            guarded(&shared, &source, || {
                run(&source, &shared, options, &wanted, &commands)
            });
        });
    started(spawned, &told, &name);
}

/// Whether the decode thread for `name` started; the player says why not,
/// as when the system has no more threads to give.
pub(in crate::media) fn started(
    spawned: std::io::Result<JoinHandle<()>>,
    shared: &Shared,
    name: &str,
) {
    if let Err(err) = spawned {
        log::error!("{name}: couldn't start decoding: {err}");
        shared.fail(format!("couldn't start decoding: {err}"));
    }
}

/// Run a decoder thread's `body`, saying why it failed, a panic as much
/// as an error, so the block says it can't play rather than waiting for
/// ever. The first thread to fail says why.
fn guarded(shared: &Shared, source: &impl Display, body: impl FnOnce() -> Result<()>) {
    let failed = match panic::catch_unwind(AssertUnwindSafe(body)) {
        Ok(Ok(())) => return,
        Ok(Err(err)) => format!("{err:#}"),
        Err(panic) => format!("the decoder stopped: {}", panic_message(&*panic)),
    };
    if shared.stopped() {
        // Closed meanwhile; nobody is looking.
        return;
    }
    log::error!("{source}: {failed}");
    shared.fail(failed);
}

/// What a caught `panic` said.
pub fn panic_message(panic: &(dyn Any + Send)) -> &str {
    panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("for no reason it gave")
}

/// How a seek lands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SeekMode {
    /// On the frame asked for, however much has to be decoded to get there.
    Exact,
    /// A skip by some seconds, forward or back: on the frame asked for when
    /// a keyframe is near before it, else on the nearest keyframe its way,
    /// which shows at once.
    Skip { forward: bool },
    /// The slider being dragged: on the frame asked for, showing frames on
    /// the way as they are decoded, and nothing after it, with no sound.
    /// One a little ahead of the frame decoded last decodes on from there.
    Scrub,
    /// A live stream, to where it is now: opened again, from the first
    /// keyframe read; the time asked for is what it was.
    Live,
}

/// A seek for the demux thread.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Seek {
    /// In `AV_TIME_BASE` units, on the file's timeline.
    target: i64,
    serial: u64,
    mode: SeekMode,
}

/// Per-seek decoding state handed to the stream decoders.
struct Session<'a> {
    shared: &'a Shared,
    name: &'a str,
    serial: u64,
    /// After a seek, output before this time is decoded but thrown away.
    seek_target: Option<f64>,
    /// The demux thread has said where the last seek landed, so its packets
    /// can be decoded.
    settled: bool,
    /// The last seek is a scrub (`SeekMode::Scrub`).
    scrub: bool,
    /// Timestamp of the start of the media, subtracted from every frame.
    /// Taken from the first packet when the container doesn't say.
    start_offset: Option<f64>,
}

impl Session<'_> {
    fn start_offset(&self) -> f64 {
        self.start_offset.unwrap_or(0.0)
    }
}

/// Open the file or stream; network reads give up once `stop` says so. An
/// HLS master playlist is cut down to the variant that plays within
/// `max_short_side` (`hls`), or played whole if that won't open.
pub(super) fn open_input(
    source: &Source,
    max_short_side: Option<u32>,
    stop: impl Fn() -> bool + Clone + Send + 'static,
) -> Result<ffmpeg::format::context::Input> {
    if let Some(variant) = hls::variant(source, max_short_side, stop.clone())? {
        match open(Path::new(&variant), source, stop.clone()) {
            Ok(input) => return Ok(input),
            Err(err) if stop() => return Err(err),
            Err(err) => {
                log::warn!("{source}: playing every variant, as one alone won't open: {err:#}")
            }
        }
    }
    open(source.location(), source, stop)
}

/// Open `location`, where `source` is.
fn open(
    location: &Path,
    source: &Source,
    stop: impl Fn() -> bool + Send + 'static,
) -> Result<ffmpeg::format::context::Input> {
    if source.is_network() {
        ffmpeg_safe::input_stream(location, stop)
    } else {
        // Reaching only files, as what a file names isn't followed elsewhere.
        ffmpeg_safe::input_file_with(location, stop, ffmpeg::Dictionary::new())
    }
    .with_context(|| format!("could not open {source}"))
}

/// The small file at `url`, such as a playlist, read whole as a stream is
/// read; `None` if it holds more than `limit` bytes. Waits on the network
/// as long as a stream would.
pub(crate) fn fetch_small(url: &str, limit: usize) -> Result<Option<fetch::Fetched>> {
    fetch::fetch(url, ffmpeg_safe::network_options(), limit, || false)
}

/// What the decode thread keeps of each stream once the demux thread has the file.
struct StreamInfo {
    index: usize,
    /// Its container's ID of it: an MP4 track's.
    id: i32,
    parameters: codec::Parameters,
    time_base: Rational,
    /// For video, when the file gives a plausible one.
    frame_rate: Option<f64>,
    /// In seconds, when the file says.
    start_time: Option<f64>,
    /// For video, the shape of its pixels, where its container gives it.
    aspect: Option<Rational>,
}

impl StreamInfo {
    fn of(stream: &ffmpeg::format::stream::Stream) -> Self {
        let time_base = stream.time_base();
        let parameters = stream.parameters();
        Self {
            index: stream.index(),
            id: stream.id(),
            // An attachment's are the file it holds: the fonts among them
            // are kept as `Decoders::fonts`, the rest not at all.
            parameters: if parameters.medium() == media::Type::Attachment {
                codec::Parameters::new()
            } else {
                parameters.clone()
            },
            time_base,
            frame_rate: ffmpeg_safe::frame_rate(stream).map(f64::from),
            start_time: (stream.start_time() != NO_PTS)
                .then(|| stream.start_time() as f64 * f64::from(time_base)),
            aspect: ffmpeg_safe::container_aspect(stream),
        }
    }

    /// As finding a video's enhancement layer takes it.
    fn as_layer(&self) -> layers::Stream<'_> {
        layers::Stream {
            index: self.index,
            parameters: &self.parameters,
            time_base: self.time_base,
        }
    }

    /// Whether the video's picture is wide (16:9) rather than 4:3, as
    /// its size and the shape of its pixels say: wide where they don't.
    fn wide(&self) -> bool {
        let shape = self
            .aspect
            .or_else(|| ffmpeg_safe::coded_aspect(&self.parameters))
            .map_or(1.0, f64::from);
        self.coded_size()
            .is_none_or(|size| Cea708::is_wide(size, shape))
    }

    /// The video's size before scaling or aspect-ratio correction.
    fn coded_size(&self) -> Option<(u32, u32)> {
        ffmpeg_safe::coded_size(&self.parameters)
    }
}

/// The decoders for the tracks playing.
struct Decoders {
    streams: Vec<StreamInfo>,
    options: DecodeOptions,
    /// The video's coded size, which bitmap subtitles are placed on when
    /// they don't say.
    canvas: Option<(u32, u32)>,
    /// The video's frames a second, which subtitle files timed in frames
    /// are timed in when they don't say how many a second.
    frame_rate: Option<f64>,
    /// The subtitle streams of the files beside the video, numbered after
    /// its streams: each file, the stream's index in it, and the SAMI
    /// class it shows, if it shows one alone.
    files: Vec<(PathBuf, usize, Option<String>)>,
    /// The fonts the file's attachments hold, which its ASS and SSA tracks,
    /// and those of the files beside it, are drawn with.
    fonts: Option<Arc<Fonts>>,
    /// The IFO beside a DVD's VOB, which its subpictures' palette is in.
    palette: Option<PathBuf>,
    /// The file it is, where it's one, whose movie may say more of its
    /// subtitles than FFmpeg gives.
    file: Option<PathBuf>,
    video: Option<VideoDecoder>,
    audio: Option<AudioDecoder>,
    subtitle: Option<SubtitleDecoder>,
    /// The packets of the subtitles playing, when they come from a file.
    subtitle_file: Option<SubtitleFile>,
    /// The subtitle file to play next, being read; what plays plays on
    /// until it is.
    reading: Option<Reading>,
    /// The number of the last pick of subtitles done.
    subtitle_pick: u64,
    /// Whether the subtitles playing show their forced events alone.
    forced_alone: bool,
    /// The CEA-608 captions the video's packets may carry.
    captions: Option<VideoCaptions>,
}

impl Decoders {
    /// For `input`'s streams, opened from `source`, none of them open.
    fn new(
        input: &ffmpeg::format::context::Input,
        options: DecodeOptions,
        source: &Source,
    ) -> Self {
        let file = match source {
            Source::File(path) => Some(path.clone()),
            Source::Url(_) => None,
        };
        Self {
            streams: input.streams().map(|s| StreamInfo::of(&s)).collect(),
            options,
            canvas: None,
            frame_rate: None,
            files: Vec::new(),
            fonts: Fonts::new(ffmpeg_safe::attached_fonts(input), None),
            palette: file.as_deref().and_then(vobsub::ifo_beside),
            file,
            video: None,
            audio: None,
            subtitle: None,
            subtitle_file: None,
            reading: None,
            subtitle_pick: 0,
            forced_alone: false,
            captions: None,
        }
    }

    /// The track playing, or for subtitles the file being read to play.
    fn selected(&self, kind: TrackKind) -> Option<usize> {
        match kind {
            TrackKind::Video => self.video.as_ref().map(|v| v.index),
            TrackKind::Audio => self.audio.as_ref().map(|a| a.index),
            TrackKind::Subtitle => self
                .reading
                .as_ref()
                .map(|reading| reading.index)
                .or_else(|| self.subtitle.as_ref().map(|s| s.index)),
        }
    }

    fn stream(&self, index: usize) -> Result<&StreamInfo> {
        self.streams
            .get(index)
            .ok_or_else(|| anyhow!("there is no stream {index}"))
    }

    /// A decoder for subtitle stream `index`.
    fn open_subtitles(&self, index: usize) -> Result<SubtitleDecoder> {
        let stream = self.stream(index)?;
        let decoder = SubtitleDecoder::new(
            index,
            &stream.parameters,
            stream.time_base,
            self.canvas,
            None,
            self.fonts.clone(),
            self.palette.as_deref(),
        )?;
        Ok(match &self.file {
            Some(path) => decoder.in_file(path, stream.id),
            None => decoder,
        })
    }

    /// Start reading subtitles `index` if they come from a file, on a
    /// thread of its own, as a file can be large and far away: they play
    /// once it is read (`take_read`). Says whether they do.
    fn read_subtitles(&mut self, index: usize, shared: &Arc<Shared>) -> Result<bool> {
        let Some(file) = index
            .checked_sub(self.streams.len())
            .and_then(|i| self.files.get(i))
        else {
            return Ok(false);
        };
        let shared = shared.clone();
        let video = external::Video {
            canvas: self.canvas,
            frame_rate: self.frame_rate,
            fonts: self.fonts.clone(),
        };
        let reading = Reading::start(file.clone(), index, video, move || {
            shared.ring();
        })?;
        self.reading = Some(reading);
        Ok(true)
    }

    /// Play the subtitle file being read once it is, from a little before
    /// the playhead, in place of what played. Says whether it was read.
    fn take_read(&mut self, demuxer: &Demuxer, shared: &Shared, name: &str) -> bool {
        let Some(read) = self.reading.as_ref().and_then(Reading::take) else {
            return false;
        };
        self.reading = None;
        match read {
            Ok((decoder, mut file)) => {
                let mut cues = shared.subtitles();
                file.seek(cues.cue_time(shared.clock().now()));
                // The other track's cues go.
                cues.clear();
                drop(cues);
                // A file's subtitles don't come from the demuxer.
                self.play_subtitles(decoder, Some(file), None, demuxer);
            }
            Err(err) => log::warn!("{name}: can't play that track: {err:#}"),
        }
        self.say_subtitles(shared);
        true
    }

    /// Say what subtitles play, and how, as of the last pick done.
    fn say_subtitles(&self, shared: &Shared) {
        shared.played_subtitles(
            self.selected(TrackKind::Subtitle),
            self.forced_alone,
            self.subtitle_pick,
        );
    }

    /// Play another track, or no subtitles (video and audio can't be turned
    /// off), as pick number `pick` asks. A track that can't be decoded
    /// leaves the one playing as it is.
    fn switch(
        &mut self,
        kind: TrackKind,
        index: Option<usize>,
        pick: u64,
        demuxer: &Demuxer,
        shared: &Arc<Shared>,
        name: &str,
    ) {
        if self.selected(kind) != index {
            // Another subtitle track shows whole.
            let forced = kind == TrackKind::Subtitle && std::mem::take(&mut self.forced_alone);
            if let Err(err) = self.try_switch(kind, index, demuxer, shared) {
                log::warn!("{name}: can't play that track: {err:#}");
                self.forced_alone = forced;
            }
        }
        // Whatever happened, say what plays.
        if kind == TrackKind::Subtitle {
            self.subtitle_pick = pick;
            self.say_subtitles(shared);
        } else {
            shared.played(kind, self.selected(kind), pick);
        }
    }

    /// Show the subtitles playing's forced events `alone`, or all of them,
    /// as pick number `pick` asks: opened again, so what shows is decoded
    /// again from the packets kept of them, or their file read again.
    fn show_forced(
        &mut self,
        alone: bool,
        pick: u64,
        demuxer: &Demuxer,
        shared: &Arc<Shared>,
        name: &str,
    ) {
        if let Some(index) = self.selected(TrackKind::Subtitle)
            && self.forced_alone != alone
        {
            self.forced_alone = alone;
            self.subtitle = None;
            self.subtitle_file = None;
            self.reading = None;
            if let Err(err) = self.try_switch(TrackKind::Subtitle, Some(index), demuxer, shared) {
                log::warn!("{name}: can't play those subtitles: {err:#}");
            }
        }
        self.subtitle_pick = pick;
        self.say_subtitles(shared);
    }

    fn try_switch(
        &mut self,
        kind: TrackKind,
        index: Option<usize>,
        demuxer: &Demuxer,
        shared: &Arc<Shared>,
    ) -> Result<()> {
        let Some(index) = index else {
            if kind == TrackKind::Subtitle {
                demuxer.select(kind, None);
                self.subtitle = None;
                self.subtitle_file = None;
                self.reading = None;
                shared.subtitles().clear();
            }
            return Ok(());
        };
        if kind == TrackKind::Subtitle {
            // Back to what plays, while another was read.
            if self.subtitle.as_ref().is_some_and(|s| s.index == index) {
                self.reading = None;
                return Ok(());
            }
            if self.play_captions(index, demuxer, shared)? || self.read_subtitles(index, shared)? {
                return Ok(());
            }
            let decoder = self.open_subtitles(index)?;
            // The other track's cues go; this one's come from the packets
            // kept of it, without a seek.
            shared.subtitles().clear();
            let queue = PacketQueue::new(index, f64::from(self.stream(index)?.time_base));
            self.play_subtitles(decoder, None, Some(queue), demuxer);
            return Ok(());
        }
        let stream = self.stream(index)?;
        let mut queue = Some(PacketQueue::new(index, f64::from(stream.time_base)));
        match kind {
            TrackKind::Video => {
                let options = self.options;
                let decoder = VideoDecoder::new(stream, options.max_short_side, options.hardware)?
                    .with_layers(stream, &self.streams);
                queue = self.video_queue(&decoder);
                shared.update_info(|info| {
                    info.video_size = Some(decoder.display_size());
                    info.orientation = decoder.orientation;
                    info.frame_rate = Some(1.0 / decoder.frame_duration);
                    info.video_codec = Some(decoder.codec_name());
                    info.video_details = Some(VideoDetails::of(&decoder.decoder));
                    info.hardware = None;
                    info.alpha = false;
                });
                self.video = Some(decoder);
            }
            TrackKind::Audio => {
                let output = shared
                    .audio()
                    .cloned()
                    .ok_or_else(|| anyhow!("no audio output device is available"))?;
                let decoder = AudioDecoder::new(stream, output)?;
                shared.update_info(|info| {
                    info.audio_codec = Some(decoder.codec_name());
                    info.audio_details = Some(AudioDetails::of(&decoder.decoder));
                });
                self.audio = Some(decoder);
            }
            TrackKind::Subtitle => unreachable!("subtitles are switched above"),
        }
        demuxer.select(kind, queue);
        Ok(())
    }

    /// Play the captions the video's packets carry, if they're track
    /// `index`: from the next decoded, in place of what played. Says
    /// whether they are.
    fn play_captions(&mut self, index: usize, demuxer: &Demuxer, shared: &Shared) -> Result<bool> {
        let Some((captions, kind)) = self
            .captions
            .as_ref()
            .and_then(|captions| Some((captions, captions.kind(index)?)))
        else {
            return Ok(false);
        };
        let video = &self.streams[captions.video];
        let decoder = SubtitleDecoder::new(
            index,
            &ffmpeg_safe::caption_parameters(),
            video.time_base,
            self.canvas,
            None,
            None,
            None,
        )?;
        let decoder = match kind {
            Kind::Cea608 => decoder,
            Kind::Cea708 => decoder.cea708(video.wide()),
        };
        shared.subtitles().clear();
        // They come with the video's packets.
        self.play_subtitles(decoder, None, None, demuxer);
        Ok(true)
    }

    /// Play `decoder`'s subtitles in place of what played (or was being
    /// read to), from `file`, or else `queue`'s packets, if any.
    fn play_subtitles(
        &mut self,
        decoder: SubtitleDecoder,
        file: Option<SubtitleFile>,
        queue: Option<PacketQueue>,
        demuxer: &Demuxer,
    ) {
        self.reading = None;
        self.subtitle = Some(decoder.forced_alone(self.forced_alone));
        self.subtitle_file = file;
        demuxer.select(TrackKind::Subtitle, queue);
    }

    /// The packets to queue for `video`: its stream's, and its enhancement
    /// layer's when that has one of its own.
    fn video_queue(&self, video: &VideoDecoder) -> Option<PacketQueue> {
        let stream = &self.streams[video.index];
        let queue = PacketQueue::new(video.index, f64::from(stream.time_base));
        Some(match video.layer_stream() {
            Some(layer) => queue.with_layer(layer, self.streams[layer].time_base, stream.time_base),
            None => queue,
        })
    }

    /// After a seek to `cue_time`, as the subtitles' own timeline has it
    /// (they may be delayed).
    fn reset(&mut self, cue_time: f64) {
        if let Some(v) = &mut self.video {
            v.reset();
        }
        if let Some(a) = &mut self.audio {
            a.reset();
        }
        if let Some(s) = &mut self.subtitle {
            s.reset();
        }
        if let Some(file) = &mut self.subtitle_file {
            file.seek(cue_time);
        }
        if let Some(captions) = &mut self.captions {
            captions.reset();
        }
    }
}

fn run(
    source: &Source,
    shared: &Arc<Shared>,
    options: DecodeOptions,
    wanted: &Wanted,
    commands: &Receiver<Command>,
) -> Result<()> {
    // The subtitle files beside it are looked for, and opened, while it
    // opens: each can take a while.
    let looking = look_for_subtitle_files(source);
    let recorded = Arc::new(AtomicBool::new(false));
    let input = open_input(source, options.max_short_side, interrupt(shared, &recorded))?;
    let name = source.name();
    let mut tracks: Vec<Track> = input.streams().filter_map(|s| Track::of(&s)).collect();
    let mut decoders = Decoders::new(&input, options, source);
    if let Some(looking) = looking {
        let found = found(&looking, || shared.stopped())?;
        add_subtitle_files(found, &mut tracks, &mut decoders);
    }

    let mut cover = open_best_video(&input, &mut decoders, options, source);
    let audio = wanted.audio_track(&tracks);
    open_audio(&input, audio, &mut decoders, shared, source)?;
    if decoders.video.is_none() && decoders.audio.is_none() {
        bail!("no playable audio or video streams");
    }
    // Sound with no picture FFmpeg reads shows one in its tags that FFmpeg
    // passes over, else the one kept beside it.
    if cover.is_none() && decoders.video.is_none() {
        let mp4 = cover_tag::is_mp4(input.format().name());
        cover_file::show(source, shared, options.max_short_side, mp4);
    }
    start_subtitles(
        wanted.subtitle_track(&tracks, decoders.selected(TrackKind::Audio)),
        &mut decoders,
        shared,
        source,
    );

    // A live stream's time starts where it was opened, not where what its
    // server keeps does: taken from its first packet.
    let live = source.is_network() && input.duration() <= 0;
    let start_offset = media_start(&decoders).filter(|_| !live);
    let recorder = recorder(&input, &decoders, live, options.live_recording, &name);
    // Read by the recording's thread alone from now on.
    recorded.store(recorder.is_some(), Ordering::Relaxed);
    let mut info = media_info(source, &input, &decoders, tracks, start_offset);
    info.seeks_back |= recorder.is_some();
    shared.set_info(info);
    if let Some(audio) = &mut decoders.audio {
        audio.due_from_the_start = start_offset.is_some();
    }

    let mut session = Session {
        shared,
        name: &name,
        serial: shared.serial(),
        seek_target: None,
        settled: true,
        scrub: false,
        start_offset,
    };
    shared.reset_queues(session.serial);

    let demuxer = start_demuxer(
        input,
        recorder,
        source,
        &decoders,
        cover.as_ref(),
        session.serial,
        shared,
    )?;
    // Stops the demux thread however this function returns.
    let _demuxer_guard = StopOnDrop(demuxer.clone());

    let mut wait: Option<Duration> = None;
    loop {
        if let Some(timeout) = wait {
            shared.wait(timeout);
        }
        let Some(Received { seek, selects }) = receive(commands) else {
            return Ok(());
        };
        for select in selects {
            match select {
                Select::Track(kind, index, pick) => {
                    decoders.switch(kind, index, pick, &demuxer, shared, &name);
                }
                Select::Forced(alone, pick) => {
                    decoders.show_forced(alone, pick, &demuxer, shared, &name);
                }
            }
        }
        if let Some((time, serial, mode)) = seek {
            seek_to(&mut session, &mut decoders, &demuxer, time, serial, mode);
        }
        settle(&mut session, &mut decoders, &demuxer);

        // Decode a packet for each output queue that has room.
        let mut progressed = decode_video(&mut session, &mut decoders, &demuxer);
        progressed |= decode_audio(&mut session, &mut decoders, &demuxer);
        progressed |= decode_subtitles(&session, &mut decoders, &demuxer);
        if let Some(c) = &mut cover
            && let Some(packet) = demuxer.take_cover()
            && let Some(image) = c.decode_still(&packet)
        {
            shared.set_cover(image);
        }

        let done = decoders.video.as_ref().is_none_or(|v| v.finished)
            && decoders.audio.as_ref().is_none_or(|a| a.finished);
        if done {
            shared.set_eof(session.serial);
        }

        // Sound playing makes room as it goes, with nothing to ring.
        let sound_room = decoders
            .audio
            .as_ref()
            .filter(|a| !done && !a.finished)
            .and_then(AudioDecoder::until_room);
        wait = (!progressed).then(|| sound_room.map_or(IDLE_WAIT, |room| room.min(IDLE_WAIT)));
    }
}

/// Look for the subtitle files beside a file, on a thread of their own,
/// which says what it found.
fn look_for_subtitle_files(source: &Source) -> Option<Receiver<Vec<Track>>> {
    match source {
        Source::File(path) => {
            let path = path.clone();
            let (found, finding) = std::sync::mpsc::sync_channel(1);
            thread::Builder::new()
                .name("subtitle files".into())
                .spawn(move || found.send(external::tracks(&path)).ok())
                .inspect_err(|err| log::warn!("{source}: not looking for subtitle files: {err}"))
                .ok()
                .map(|_| finding)
        }
        _ => None,
    }
}

/// What `looking` finds, none if it failed; or an error once it's
/// `stopped` first, the search left to end alone, as it may not.
fn found<T>(looking: &Receiver<T>, stopped: impl Fn() -> bool) -> Result<Option<T>> {
    loop {
        match looking.recv_timeout(SUBTITLE_FILES_WAIT) {
            Ok(found) => return Ok(Some(found)),
            Err(RecvTimeoutError::Disconnected) => return Ok(None),
            Err(RecvTimeoutError::Timeout) if stopped() => {
                bail!("closed while looking for the subtitle files beside it")
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Add the subtitle files `found` beside it to its tracks, after its own
/// streams.
fn add_subtitle_files(found: Option<Vec<Track>>, tracks: &mut Vec<Track>, decoders: &mut Decoders) {
    for mut track in found.unwrap_or_default() {
        let Some(file) = track.file.clone() else {
            continue;
        };
        track.index = decoders.streams.len() + decoders.files.len();
        decoders
            .files
            .push((file.path, file.stream, track.class.clone()));
        tracks.push(track);
    }
}

/// The video stream of `input` that plays: FFmpeg's best, else its first,
/// but never Dolby Vision's enhancement layer, which plays with its base
/// layer. It may be a picture attached to the file, its cover.
pub(in crate::media) fn best_video(
    input: &ffmpeg::format::context::Input,
) -> Option<ffmpeg::format::stream::Stream<'_>> {
    let shown = |stream: &ffmpeg::format::stream::Stream| {
        !DolbyVision::of(&stream.parameters()).is_some_and(DolbyVision::is_layer_only)
    };
    input
        .streams()
        .best(media::Type::Video)
        .filter(shown)
        .or_else(|| {
            input
                .streams()
                .find(|s| s.parameters().medium() == media::Type::Video && shown(s))
        })
}

/// Play the best video stream, or keep it as the cover when it is a
/// picture attached to the file, which is returned.
fn open_best_video(
    input: &ffmpeg::format::context::Input,
    decoders: &mut Decoders,
    options: DecodeOptions,
    source: &Source,
) -> Option<VideoDecoder> {
    let mut cover: Option<VideoDecoder> = None;
    if let Some(stream) = best_video(input) {
        let is_cover = stream.disposition().contains(Disposition::ATTACHED_PIC);
        let hardware = options.hardware && !is_cover;
        let info = &decoders.streams[stream.index()];
        match VideoDecoder::new(info, options.max_short_side, hardware) {
            Ok(decoder) if is_cover => cover = Some(decoder),
            Ok(decoder) => {
                decoders.canvas = info.coded_size();
                decoders.frame_rate = info.frame_rate;
                decoders.captions = VideoCaptions::of(info);
                decoders.video = Some(decoder.with_layers(info, &decoders.streams));
            }
            Err(err) => log::warn!("{source}: skipping video: {err:#}"),
        }
    }
    cover
}

/// Play the audio stream `wanted` (`picking::Wanted`), else the best one.
/// With no audio device, or sound that can't play, a video plays without
/// it, and sound alone says why it can't.
fn open_audio(
    input: &ffmpeg::format::context::Input,
    wanted: Option<usize>,
    decoders: &mut Decoders,
    shared: &Shared,
    source: &Source,
) -> Result<()> {
    let best = || input.streams().best(media::Type::Audio).map(|s| s.index());
    if let Some(index) = wanted.or_else(best) {
        match shared.audio() {
            Some(output) => match AudioDecoder::new(&decoders.streams[index], output.clone()) {
                Ok(decoder) => decoders.audio = Some(decoder),
                Err(err) if decoders.video.is_none() => return Err(err),
                Err(err) => log::warn!("{source}: skipping audio: {err:#}"),
            },
            None if decoders.video.is_none() => bail!("no audio output device is available"),
            None => log::warn!("{source}: no audio device, playing video only"),
        }
    }
    Ok(())
}

/// Start the subtitles to show from the start, as `showing` has them, if
/// any, as `picking::Wanted` picks them.
fn start_subtitles(
    showing: Option<Showing>,
    decoders: &mut Decoders,
    shared: &Arc<Shared>,
    source: &Source,
) {
    if let Some(Showing { index, forced }) = showing {
        decoders.forced_alone = forced;
        let started = decoders.read_subtitles(index, shared).and_then(|read| {
            if !read {
                let decoder = decoders.open_subtitles(index)?;
                decoders.subtitle = Some(decoder.forced_alone(forced));
            }
            Ok(())
        });
        if let Err(err) = started {
            log::warn!("{source}: skipping subtitles: {err:#}");
        }
    }
}

/// Where the media starts: the earliest start of the video and audio
/// playing, when each of them says.
fn media_start(decoders: &Decoders) -> Option<f64> {
    let start_times: Vec<Option<f64>> = [TrackKind::Video, TrackKind::Audio]
        .into_iter()
        .filter_map(|kind| decoders.selected(kind))
        .map(|index| decoders.streams[index].start_time)
        .collect();
    if start_times.iter().all(Option::is_some) {
        Some(
            start_times
                .into_iter()
                .flatten()
                .fold(f64::INFINITY, f64::min),
        )
    } else {
        None
    }
}

/// What the player shows of the media opened, before anything plays.
fn media_info(
    source: &Source,
    input: &ffmpeg::format::context::Input,
    decoders: &Decoders,
    tracks: Vec<Track>,
    start_offset: Option<f64>,
) -> MediaInfo {
    let duration = (input.duration() > 0).then(|| input.duration() as f64 / AV_TIME_BASE);
    // On the playback timeline, which starts where the streams do.
    let offset = start_offset.unwrap_or(0.0);
    let chapters = chapters(input, offset);
    let video = decoders.video.as_ref();
    let audio = decoders.audio.as_ref();
    // A file with only sound may keep its tags on it, as Ogg does.
    let sound = video
        .is_none()
        .then(|| decoders.selected(TrackKind::Audio))
        .flatten();
    let tag = |key| tag(input, sound, key);
    let live = source.is_network() && duration.is_none();
    MediaInfo {
        duration,
        live,
        // Or in what's recorded of it, for other live streams.
        seeks_back: live && input.format().name() == "hls",
        has_video: video.is_some(),
        has_audio: audio.is_some(),
        video_size: video.map(|v| v.display_size()),
        orientation: video.map(|v| v.orientation).unwrap_or_default(),
        frame_rate: video.map(|v| 1.0 / v.frame_duration),
        video_codec: video.map(|v| v.codec_name()),
        audio_codec: audio.map(|a| a.codec_name()),
        hardware: None,
        alpha: false,
        title: tag(c"title"),
        artist: tag(c"artist"),
        album: tag(c"album"),
        album_artist: tag(c"album_artist"),
        video_track: decoders.selected(TrackKind::Video),
        audio_track: decoders.selected(TrackKind::Audio),
        subtitle_track: decoders.selected(TrackKind::Subtitle),
        forced_subtitles: decoders.forced_alone && decoders.selected(TrackKind::Subtitle).is_some(),
        tracks,
        container: ContainerDetails::of(input),
        video_details: video.map(|v| VideoDetails::of(&v.decoder)),
        audio_details: audio.map(|a| AudioDetails::of(&a.decoder)),
        chapters,
    }
}

/// The file's tag `key`, or the stream `sound`'s if the file has none.
fn tag(input: &ffmpeg::format::context::Input, sound: Option<usize>, key: &CStr) -> Option<String> {
    ffmpeg_safe::tag(&input.metadata(), key).or_else(|| {
        sound
            .and_then(|index| input.stream(index))
            .and_then(|stream| ffmpeg_safe::tag(&stream.metadata(), key))
    })
}

/// The file's chapters, in order, on the playback timeline, which starts
/// `offset` into the file.
pub(super) fn chapters(input: &ffmpeg::format::context::Input, offset: f64) -> Vec<Chapter> {
    let mut chapters: Vec<Chapter> = input
        .chapters()
        .map(|chapter| {
            let base = chapter.time_base();
            let seconds =
                |at: i64| at as f64 * f64::from(base.numerator()) / f64::from(base.denominator());
            Chapter {
                start: (seconds(chapter.start()) - offset).max(0.0),
                end: seconds(chapter.end()) - offset,
                title: ffmpeg_safe::tag(&chapter.metadata(), c"title"),
            }
        })
        .collect();
    chapters.sort_by(|a, b| a.start.total_cmp(&b.start));
    chapters
}

/// Whether a read of the input should give up, as `shared` says; once it's
/// `recorded`, only as it stops, a seek being in the recording.
fn interrupt(
    shared: &Arc<Shared>,
    recorded: &Arc<AtomicBool>,
) -> impl Fn() -> bool + Clone + Send + 'static {
    let (shared, recorded) = (shared.clone(), recorded.clone());
    move || {
        if recorded.load(Ordering::Relaxed) {
            shared.stopped()
        } else {
            shared.interrupted()
        }
    }
}

/// A live stream's recording of up to `capacity` bytes, to seek back in,
/// unless its server keeps what it plays, as HLS's does, or none is asked
/// for; none if it can't be made. Seeks go by the picture the decoders
/// play, else the sound.
fn recorder(
    input: &ffmpeg::format::context::Input,
    decoders: &Decoders,
    live: bool,
    capacity: u64,
    name: &str,
) -> Option<timeshift::Recorder> {
    if !live || capacity == 0 || input.format().name() == "hls" {
        return None;
    }
    let streams = input
        .streams()
        .map(|stream| timeshift::Stream {
            time_base: f64::from(stream.time_base()),
            picture: stream.parameters().medium() == media::Type::Video
                && !stream.disposition().contains(Disposition::ATTACHED_PIC),
        })
        .collect();
    let by = decoders
        .selected(TrackKind::Video)
        .or(decoders.selected(TrackKind::Audio))
        .unwrap_or(0);
    timeshift::record(streams, by, capacity)
        .inspect_err(|err| log::warn!("{name}: it won't seek, as it can't be recorded: {err}"))
        .ok()
}

/// Start the demux thread reading the tracks the decoders play, and the
/// other subtitle tracks' packets to keep: from `input`, or from its
/// recording, while a thread of its own records it with `recorder`.
fn start_demuxer(
    input: ffmpeg::format::context::Input,
    recorder: Option<timeshift::Recorder>,
    source: &Source,
    decoders: &Decoders,
    cover: Option<&VideoDecoder>,
    serial: u64,
    shared: &Arc<Shared>,
) -> Result<Arc<Demuxer>> {
    let name = source.name();
    let queue = |kind: TrackKind| {
        decoders
            .selected(kind)
            .map(|index| PacketQueue::new(index, f64::from(decoders.streams[index].time_base)))
    };
    let demuxer = Arc::new(Demuxer {
        packets: Mutex::new(Packets {
            video: decoders
                .video
                .as_ref()
                .and_then(|video| decoders.video_queue(video)),
            audio: queue(TrackKind::Audio),
            // A file's subtitles don't come from the demuxer, and are still
            // being read.
            subtitle: decoders
                .subtitle
                .as_ref()
                .map(|s| PacketQueue::new(s.index, f64::from(decoders.streams[s.index].time_base))),
            spare: decoders
                .streams
                .iter()
                .filter(|s| ffmpeg_safe::is_subtitles(&s.parameters))
                .map(|s| PacketQueue::new(s.index, f64::from(s.time_base)))
                .collect(),
            cover_index: cover.map(|c| c.index),
            cover: None,
            cover_seen: false,
            bytes: 0,
            serial,
            eof: false,
            seek: None,
            scrubbing: false,
            landed: None,
            stopped: false,
        }),
        wake: Condvar::new(),
        limits: if source.is_network() {
            STREAM_READ_AHEAD
        } else {
            FILE_READ_AHEAD
        },
        shared: shared.clone(),
    });
    if let Some(mut recorder) = recorder {
        let reader = {
            let shared = shared.clone();
            recorder.reader(move || shared.interrupted())
        };
        let (shared, name) = (shared.clone(), name.to_owned());
        spawn_demux(reader, &demuxer, name.clone())?;
        thread::Builder::new()
            .name(format!("record {name}"))
            .spawn(move || {
                guarded(&shared, &name, || {
                    timeshift::keep(input, &mut recorder, || shared.stopped(), &name);
                    Ok(())
                });
            })
            .context("starting the recording thread")?;
    } else {
        let (source, max_short_side) = (source.clone(), decoders.options.max_short_side);
        let reopen = {
            let shared = shared.clone();
            move || {
                let shared = shared.clone();
                open_input(&source, max_short_side, move || shared.stopped())
            }
        };
        spawn_demux(Opened { input, reopen }, &demuxer, name.to_owned())?;
    }
    Ok(demuxer)
}

/// Start the demux thread reading `feed` into `demuxer`'s queues.
fn spawn_demux(
    feed: impl Feed + Send + 'static,
    demuxer: &Arc<Demuxer>,
    name: String,
) -> Result<()> {
    let demuxer = demuxer.clone();
    thread::Builder::new()
        .name(format!("demux {name}"))
        .spawn(move || {
            guarded(&demuxer.shared, &name, || {
                demux(feed, &demuxer, &name);
                Ok(())
            });
        })
        .context("starting the demux thread")?;
    Ok(())
}

/// The commands sent since the decode thread last looked.
struct Received {
    /// The latest seek, as `(time, serial, mode)`.
    seek: Option<(f64, u64, SeekMode)>,
    /// Each pick, in turn.
    selects: Vec<Select>,
}

/// A pick, with its number: of a track of a kind, or none, or of the
/// subtitles' forced events alone or not.
enum Select {
    Track(TrackKind, Option<usize>, u64),
    Forced(bool, u64),
}

/// Take the commands waiting, or `None` once the decode thread should stop.
/// Seeks are coalesced so dragging a slider only seeks to the latest spot.
fn receive(commands: &Receiver<Command>) -> Option<Received> {
    let mut seek = None;
    let mut selects = Vec::new();
    let first = match commands.try_recv() {
        Ok(command) => Some(command),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => return None,
    };
    if let Some(mut command) = first {
        loop {
            match command {
                Command::Stop => return None,
                Command::Seek { time, serial, mode } => seek = Some((time, serial, mode)),
                Command::Select { kind, index, pick } => {
                    selects.push(Select::Track(kind, index, pick));
                }
                Command::Forced { alone, pick } => selects.push(Select::Forced(alone, pick)),
            }
            command = match commands.try_recv() {
                Ok(next) => next,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return None,
            };
        }
    }
    Some(Received { seek, selects })
}

/// Seek to `time`, or for a scrub a little ahead of where decoding is,
/// decode on to it.
fn seek_to(
    session: &mut Session,
    decoders: &mut Decoders,
    demuxer: &Demuxer,
    time: f64,
    serial: u64,
    mode: SeekMode,
) {
    let shared = session.shared;
    let scrub = mode == SeekMode::Scrub;
    // A scrub a little ahead of where decoding is gets there sooner
    // decoding on than from a keyframe.
    let decode_on = scrub
        && session.scrub
        && session.settled
        && decoders
            .video
            .as_ref()
            .is_some_and(|v| v.reaches(time, session.seek_target));
    if decode_on && demuxer.renumber(serial) {
        if let Some(v) = &mut decoders.video {
            v.retarget();
        }
    } else {
        let target = ((time + session.start_offset()).max(0.0) * AV_TIME_BASE) as i64;
        demuxer.seek(Seek {
            target,
            serial,
            mode,
        });
        let cue_time = shared.subtitles().cue_time(time);
        decoders.reset(cue_time);
        session.settled = false;
    }
    session.serial = serial;
    // Where a live stream is now is known once it has landed.
    session.seek_target = (mode != SeekMode::Live).then_some(time);
    session.scrub = scrub;
    shared.reset_queues(serial);
}

/// Settle the last seek once the demux thread says where it landed. A
/// skip may land on a keyframe away from where it was asked to; its
/// packets wait until that's known.
fn settle(session: &mut Session, decoders: &mut Decoders, demuxer: &Demuxer) {
    let (shared, name) = (session.shared, session.name);
    if !session.settled
        && let Some(landed) = demuxer.landed(session.serial)
    {
        session.settled = true;
        if let Some(keyframe) = landed {
            let time = keyframe - session.start_offset();
            log::debug!("{name}: skipped to the keyframe at {time:.2}s");
            session.seek_target = Some(time);
            shared.set_landed(session.serial, time);
            if let Some(file) = &mut decoders.subtitle_file {
                file.seek(shared.subtitles().cue_time(time));
            }
        }
    }
}

/// Decode a video packet if the frames queued have room; a scrub stops at
/// the frame asked for. Says whether it got anywhere.
fn decode_video(session: &mut Session, decoders: &mut Decoders, demuxer: &Demuxer) -> bool {
    let shared = session.shared;
    let mut progressed = false;
    let video_room = session.settled
        && decoders.video.as_ref().is_some_and(|v| {
            !v.finished
                && !(session.scrub && v.reached)
                && shared.queued_frames() < v.max_queued_frames()
        });
    if video_room && let Some(v) = &mut decoders.video {
        match demuxer.pop(TrackKind::Video, session.serial) {
            Next::Packet(packet) => {
                session.start_offset = session
                    .start_offset
                    .or_else(|| packet_time(&packet, v.time_base));
                v.decode(&packet, session);
                read_captions(&packet, decoders, session);
                progressed = true;
            }
            Next::End => {
                v.finish(session);
                if v.finished
                    && let Some(captions) = &mut decoders.captions
                {
                    // It decodes them if they're what's playing.
                    let decoder = decoders.subtitle.as_mut();
                    captions.finish(decoder, session.start_offset(), |cue| {
                        queue_cue(cue, session);
                    });
                }
                progressed = true;
            }
            Next::Later => shared.set_video_ended(session.serial),
            Next::Wait => {}
        }
    }
    progressed
}

/// Read a packet of the video for the captions it carries: their track,
/// once one does, and their cues, while they play.
fn read_captions(packet: &ffmpeg::Packet, decoders: &mut Decoders, session: &Session) {
    let first = decoders.streams.len() + decoders.files.len();
    let Some(captions) = decoders
        .captions
        .as_mut()
        .filter(|captions| captions.video == packet.stream())
    else {
        return;
    };
    // It decodes them if they're what's playing.
    let decoder = decoders.subtitle.as_mut();
    captions.read(packet, decoder, session.start_offset(), |cue| {
        queue_cue(cue, session);
    });
    while let Some((index, kind)) = captions.number(first) {
        let track = Track::captions(index, captions.video, kind);
        session.shared.update_info(|info| info.tracks.push(track));
    }
}

/// Decode an audio packet if the sound queued has room; a scrub is silent.
/// Says whether it got anywhere.
fn decode_audio(session: &mut Session, decoders: &mut Decoders, demuxer: &Demuxer) -> bool {
    if session.scrub {
        return drop_audio(session, demuxer);
    }
    let mut progressed = false;
    let audio_room = session.settled
        && decoders
            .audio
            .as_ref()
            .is_some_and(|a| !a.finished && a.has_room());
    if audio_room && let Some(a) = &mut decoders.audio {
        match demuxer.pop(TrackKind::Audio, session.serial) {
            Next::Packet(packet) => {
                session.start_offset = session
                    .start_offset
                    .or_else(|| packet_time(&packet, a.time_base));
                a.decode(&packet, session);
                progressed = true;
            }
            Next::End => {
                a.finish(session);
                progressed = true;
            }
            Next::Later => session.shared.set_audio_ended(session.serial),
            Next::Wait => {}
        }
    }
    progressed
}

/// Drop an audio packet read while scrubbing: a scrub is silent, and ends
/// in a seek that reads it again. Kept, the sound would fill what can be
/// queued, and the picture would be read no further. Says whether it did.
fn drop_audio(session: &Session, demuxer: &Demuxer) -> bool {
    matches!(
        demuxer.pop(TrackKind::Audio, session.serial),
        Next::Packet(_)
    )
}

/// Subtitles are few and small, and each has to be ready before its
/// time, so they are decoded as soon as they are read. A subtitle
/// file is read all at once, so it is decoded as the playhead nears.
/// Says whether any were.
fn decode_subtitles(session: &Session, decoders: &mut Decoders, demuxer: &Demuxer) -> bool {
    let shared = session.shared;
    let mut progressed = decoders.take_read(demuxer, shared, session.name);
    if let Some(s) = &mut decoders.subtitle
        && session.settled
    {
        match &mut decoders.subtitle_file {
            Some(file) => {
                let now = shared.clock().now();
                let until = shared.subtitles().cue_time(now) + SUBTITLE_FILE_AHEAD;
                while let Some(due) = file.next(until) {
                    progressed = true;
                    // Its times start with the video's.
                    due.cues(s, 0.0, |cue| queue_cue(cue, session));
                }
            }
            None => {
                while let Next::Packet(packet) = demuxer.pop(TrackKind::Subtitle, session.serial) {
                    progressed = true;
                    s.decode(&packet, session.start_offset(), |cue| {
                        queue_cue(cue, session);
                    });
                }
            }
        }
    }
    progressed
}

/// Add a decoded cue to those around the playhead. Those over before a
/// seek's target are kept too, for going back.
fn queue_cue(cue: Cue, session: &Session) {
    let now = session.shared.clock().now();
    let mut cues = session.shared.subtitles();
    cues.prune(now);
    cues.push(cue);
}

fn rational(r: Rational) -> Option<f64> {
    (r.numerator() > 0 && r.denominator() > 0).then(|| f64::from(r))
}

fn codec_name(id: codec::Id) -> String {
    format!("{id:?}").to_lowercase()
}

#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;
