//! Reads and decodes one file or stream for a player.
//!
//! Each player has two threads. The demux thread reads compressed packets into
//! one queue for each stream. It reads about 1 second ahead for a file. For a
//! network stream, it reads up to 15 seconds ahead, so that a slow connection
//! does not interrupt playback. The decode thread turns the packets into
//! frames that are ready to show, and into sound for the
//! [`AudioSource`](crate::audio::AudioSource) of the player. It decodes only
//! while there is room in a queue, so the memory use stays limited.
//!
//! [`spawn`] starts the threads. The player sends each [`Command`] to them
//! through a channel, and reads the results from [`Shared`]. What the threads
//! find out about the media comes to the player through a channel too.
//!
//! # Pictures
//!
//! A frame is normally a BGRA image. On macOS, frames that were decoded in
//! hardware stay on the GPU, and most frames that were decoded in software are
//! copied to it. On Linux, the GPU gets most frames as Y'CbCr planes and
//! converts them. An HDR frame that becomes an image is tone mapped for an SDR
//! screen, after the reshaping that some Dolby Vision video needs.
//!
//! # Tracks
//!
//! One video, one audio and one subtitle track play at a time, and each can be
//! changed during playback. Subtitles are decoded into cues as soon as they
//! are read. Subtitles from a separate file are decoded a little ahead of the
//! playhead.
//!
//! The latest packets of the other subtitle tracks are kept for a few seconds.
//! A newly selected subtitle track can therefore show without a seek, which
//! drops the queued frames.
//!
//! # Cover art
//!
//! Media without video shows the cover art from its tags, or a cover file from
//! the same folder.

mod audio;
mod captions;
mod center;
mod convert;
pub(crate) mod cover_file;
mod cover_tag;
mod decoders;
mod demux;
mod downloads;
pub(super) mod fetch;
pub mod hooks;
mod ladder;
mod media_playlist;
mod open;
mod part;
mod prefetch;
pub mod preview;
mod projection;
mod report;
mod rest;
mod segments;
mod shared;
mod sound_file;
mod splice;
mod timeshift;
mod versions;
mod video;
mod whole;

use std::fmt::Display;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use ::decoders::pool::Pool;
use anyhow::{Result, bail};
use ffmpeg::{Rational, codec, media};
use ffmpeg_next as ffmpeg;
use subtitles::captions::Cea708;
use subtitles::{CueTiming, FontLoader};

pub use convert::output_size;
pub(super) use convert::{convert_pixels, set_aspect, set_colors, set_colorspace};
#[cfg(any(test, feature = "testing"))]
pub use demux::hooks::PANICS_IN_DEMUX;
pub(crate) use demux::{EXACT_SKIP, MAX_DAMAGED};
pub use downloads::Downloads;
pub(crate) use open::open_file;
pub use open::{Listed, OpenedAgain, Place, open_again, open_input};
pub(super) use open::{best_video, chapters};
pub use part::{Part, PartSource};
pub use prefetch::{Around, Prefetch};
pub(crate) use preview::{Ask, Preview};
pub use preview::{Previewed, Thumbnail};
pub(crate) use report::Report;
pub(crate) use shared::FIRST_SERIAL;
#[cfg(any(test, feature = "testing"))]
pub use shared::hooks::{HELD_COVERS, HELD_KNOWN, HELD_MEDIA};
pub use shared::{Shared, VideoFrame};
pub use timeshift::unlisted_file;
pub(super) use video::{Threading, open_video, thread_count};

use self::hooks::Hooks as _;
use super::certificates::Certificates;
use super::chapters::Chapters;
use super::cover::Found;
use super::details::{AudioDetails, ContainerDetails, VideoDetails};
use super::filtering::SharedFilters;
use super::frame_cache::{self, Follow, Followed, Joined, Made};
use super::loudness::{self, Measured};
use super::orientation::Orientation;
use super::picking::Wanted;
use super::picture::SharedTone;
use super::source::Source;
use super::sphere::Immersive;
use super::tags::Tags;
use super::tracks::{Track, TrackKind};
use audio::AudioDecoder;
use decoders::{Decoders, Follows};
use demux::{Demuxer, Next, StopOnDrop, packet_time};
use open::{
    Feeding, Looking, PICK_WAIT, add_files, found, interrupt, look_for_files, media_info,
    media_start, open_audio, open_best_video, open_playing, recorder, start_demuxer,
    start_subtitles, waits_for_files,
};
use rest::Rest;
use video::VideoDecoder;

/// How far ahead of the playhead a subtitle file is decoded.
const SUBTITLE_FILE_AHEAD: f64 = 2.0;
/// How long the decode thread waits, at most, with nothing to do as it
/// plays or works. What it waits for rings it awake sooner; only time
/// brings a subtitle file's next cues within reach, and they are decoded
/// seconds early. Paused with nothing to do, time brings it nothing but
/// its rest, so it sleeps till that or a ring.
const IDLE_WAIT: Duration = Duration::from_millis(250);
/// How long it waits for something to do while it rests.
const RESTING_WAIT: Duration = Duration::from_secs(1);
const AV_TIME_BASE: f64 = 1_000_000.0;
const NO_PTS: i64 = i64::MIN;

/// A request to the decode thread.
pub enum Command {
    /// Move to another position.
    Seek {
        /// The new position in seconds.
        time: f64,
        /// The serial of the seek, from [`Shared::new_serial`].
        serial: u64,
        /// How the seek lands.
        mode: SeekMode,
    },
    /// Play another track, or none.
    ///
    /// The packets of a new audio or video track are read from the current
    /// position of the demux thread. Send a seek to the playhead after this
    /// command, so that the track starts there. Subtitles start with the
    /// packets that were kept, and need no seek.
    Select {
        /// The kind of the track.
        kind: TrackKind,
        /// The index of the track, or `None` to play no track of this kind.
        index: Option<usize>,
        /// The number of the selection. Each selection of a kind of track gets
        /// the next number.
        pick: u64,
    },
    /// Add the tracks of other files, such as subtitle and sound files.
    Add {
        /// The tracks. No other track of the player has their indices.
        tracks: Vec<Track>,
    },
    /// Show only the forced events of the current subtitles, or all events.
    ///
    /// Forced events are lines that every viewer needs, such as translations
    /// of signs. The subtitles start again with the packets that were kept.
    Forced {
        /// Whether only the forced events are shown.
        alone: bool,
        /// The number of the selection. Each selection of a kind of track gets
        /// the next number.
        pick: u64,
    },
    /// Read the subtitles in the video file as a whole, or together with the
    /// video.
    ///
    /// Subtitles must be read as a whole if they show earlier than their
    /// packets arrive. This happens, for example, if they were timed for
    /// another frame rate.
    Whole {
        /// Whether the subtitles are read as a whole.
        whole: bool,
        /// The number of the selection. Each selection of a kind of track gets
        /// the next number.
        pick: u64,
    },
    /// Show the subtitles at other times.
    ///
    /// The thread decodes the cues of a separate file shortly before they show,
    /// so it must know the delay and the speed.
    Timing(CueTiming),
    /// Open the video decoder again after it was closed during a long pause.
    ///
    /// The player sends this before it plays or steps, so that playback
    /// continues from the queued frames. If the decoder is open, it stays open
    /// for a while.
    Wake,
    /// Keep frames in the cache of the file from now on, which other players
    /// of the file use too.
    Join {
        /// The place of the player in that cache.
        place: frame_cache::Place,
        /// The cache that the player had for itself. Its frames move into the
        /// cache of the file, and then the player leaves it.
        before: Joined,
    },
    /// Keep the video decoder open during a long pause, or let it close again.
    ///
    /// This is needed, for example, while the block casts.
    StayAwake(bool),
    /// Stop decoding and end the thread.
    Stop,
}

/// What is known about an open file or stream.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaInfo {
    /// The duration in seconds, or `None` if it is not known.
    pub duration: Option<f64>,
    /// Whether this is a network stream without an end.
    pub live: bool,
    /// Whether a live stream can go back.
    ///
    /// This is possible within the part that an HLS server keeps, or within
    /// the recording that Plays makes of other live streams.
    pub seeks_back: bool,
    /// Whether there is video that can play. Cover art does not count.
    pub has_video: bool,
    /// Whether there is audio that can play.
    pub has_audio: bool,
    /// The width and height that the video is shown at, in pixels.
    ///
    /// The pixel aspect ratio and the size limit are applied, but not the
    /// rotation in `orientation`.
    pub video_size: Option<(u32, u32)>,
    /// The rotation and mirroring of the video that the file gives.
    pub orientation: Orientation,
    /// What the file says about the projection of 360° and 180° video, and
    /// about the pictures of 3D video.
    pub immersive: Immersive,
    /// The frame rate of the video in frames per second.
    pub frame_rate: Option<f64>,
    /// The name of the video codec in lowercase, such as "hevc".
    pub video_codec: Option<String>,
    /// The name of the audio codec in lowercase, such as "aac".
    pub audio_codec: Option<String>,
    /// The name of the hardware decoding API, such as "VideoToolbox".
    ///
    /// `None` if the video is decoded in software, and until the first frame
    /// is decoded.
    pub hardware: Option<&'static str>,
    /// Whether the pictures have transparency, as in ProRes 4444. This is
    /// known after the first frame is decoded.
    pub alpha: bool,
    /// The tags of the file, such as the title and the artist.
    pub tags: Tags,
    /// All tracks that can play.
    ///
    /// The tracks of the file come first, in the order of the file. The tracks
    /// of subtitle files beside it, tracks that were added, and captions that
    /// were found during playback follow.
    pub tracks: Vec<Track>,
    /// The index of the video track that plays.
    pub video_track: Option<usize>,
    /// The index of the audio track that plays.
    pub audio_track: Option<usize>,
    /// The index of the subtitle track that plays.
    pub subtitle_track: Option<usize>,
    /// Whether the current subtitles show only their forced events.
    pub forced_subtitles: bool,
    /// Details of the file or stream as a whole.
    pub container: ContainerDetails,
    /// Details of the video stream that plays.
    pub video_details: Option<VideoDetails>,
    /// Details of the audio stream that plays.
    pub audio_details: Option<AudioDetails>,
    /// The chapters of the file, in order.
    pub chapters: Chapters,
    /// The time in the timestamps of the file where the media starts, in
    /// seconds. The times of all tracks count from here.
    pub start: f64,
}

impl MediaInfo {
    /// Returns the size of the video after the rotation that the file gives.
    pub fn upright_size(&self) -> Option<(u32, u32)> {
        let (width, height) = self.video_size?;
        Some(if self.orientation.is_sideways() {
            (height, width)
        } else {
            (width, height)
        })
    }

    /// Returns the index of the track of `kind` that plays.
    pub fn selected(&self, kind: TrackKind) -> Option<usize> {
        match kind {
            TrackKind::Video => self.video_track,
            TrackKind::Audio => self.audio_track,
            TrackKind::Subtitle => self.subtitle_track,
        }
    }

    /// Records that the track `index` plays for `kind`.
    ///
    /// A new subtitle track shows all its events, so this also resets
    /// `forced_subtitles`.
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

    /// Returns the loudness in LUFS of the audio track that plays, if it is
    /// known.
    pub fn loudness(&self) -> Option<f32> {
        let index = self.audio_track?;
        self.tracks(TrackKind::Audio)
            .find(|track| track.index == index)?
            .loudness
    }

    /// Give an audio track the loudness it was `measured` to have, unless its
    /// tags say it.
    pub(crate) fn measured(&mut self, measured: Measured) {
        let mut sounds = (self.tracks.iter_mut()).filter(|track| track.kind == TrackKind::Audio);
        if let Some(track) = sounds.find(|track| track.index == measured.track) {
            track.loudness.get_or_insert(measured.loudness);
        }
    }

    /// Returns the tracks of `kind`.
    pub fn tracks(&self, kind: TrackKind) -> impl Iterator<Item = &Track> {
        self.tracks.iter().filter(move |track| track.kind == kind)
    }
}

/// How a player decodes its media.
#[derive(Clone)]
pub struct DecodeOptions {
    /// The limit for the shorter side of the video, in pixels. Larger video is
    /// scaled down. `None` means no limit.
    pub max_short_side: Option<u32>,
    /// Whether to decode video on the GPU if it can.
    pub hardware: bool,
    /// The size in bytes of the recording of a live stream, which makes it
    /// possible to go back.
    ///
    /// It is not used for HLS, where the server keeps a part of the stream. 0
    /// turns the recording off.
    pub live_recording: u64,
    /// The certificates of the servers that the source and its cover art come
    /// from, if no certificate authority has signed them.
    pub certificates: Certificates,
    /// Where the decoders come from.
    pub decoders: Arc<Pool>,
    /// The gamma and the tone mapping of the pictures. A change applies to the
    /// next frame.
    pub tone: SharedTone,
    /// The filters for the frames. A change applies to the next frame.
    pub filters: SharedFilters,
    /// Where the fonts go that ASS and SSA subtitles bring, before the first
    /// cue that uses them. See [`Resources::fonts`](crate::Resources::fonts).
    pub fonts: Option<Arc<dyn FontLoader>>,
}

/// Starts to decode `source` on a new thread.
///
/// The thread carries out the requests from `commands`, and puts frames, sound
/// and errors into `shared`. `wanted` says which tracks to play first. `tone`
/// and `filters` are the settings of the block, and a change of them applies
/// to the next frame. The frames that the player keeps go into the cache of
/// `place`, until [`Command::Join`] gives another.
pub fn spawn(
    source: Source,
    shared: Arc<Shared>,
    options: DecodeOptions,
    wanted: Wanted,
    commands: Receiver<Command>,
    place: frame_cache::Place,
) {
    let name = source.name();
    let told = shared.clone();
    let spawned = thread::Builder::new()
        .name(::decoders::thread_name("decode", &name))
        .spawn(move || {
            // What tells its file apart is read here, as reading it may
            // wait on the file's disk.
            let limit = options.max_short_side;
            shared.told_apart(frame_cache::file_key(&source, limit));
            guarded(&shared, &source, || {
                run(&source, &shared, options, &wanted, &commands, place)
            });
            // It decodes no more, failed or done: a test waiting on it
            // looks again.
            hooks::changed();
        });
    started(spawned, &told, &name);
}

/// Whether the decode thread for `name` started; the player says why not,
/// as when the system has no more threads to give.
pub(crate) fn started(spawned: std::io::Result<JoinHandle<()>>, shared: &Shared, name: &str) {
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
        Err(panic) => format!("the decoder stopped: {}", threads::panic_message(&*panic)),
    };
    if shared.stopped() {
        // Closed meanwhile; nobody is looking.
        return;
    }
    log::error!("{source}: {failed}");
    shared.fail(failed);
}

/// Where a stream asks to start, but at its first segment, or a live one's
/// third from the end.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Partway {
    /// This many seconds into one that ends, opened at its start.
    At(f64),
    /// This many seconds behind the live edge, where it's opened.
    Behind(f64),
}

/// How a seek lands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SeekMode {
    /// Land on the requested frame, even if many frames must be decoded first.
    Exact,
    /// Land on the frame with this timestamp, in the time base of the video
    /// stream.
    ///
    /// The time in the command is the time of that frame. A time alone does
    /// not always find it: a container can round the times of its frames, and
    /// the frame before then seems to last until after it.
    Frame { timestamp: i64 },
    /// Skip some seconds, forward or back.
    ///
    /// The seek lands on the requested frame if a keyframe is at most 1 second
    /// before it. Otherwise it lands on the nearest keyframe in the direction
    /// of the skip, which shows immediately.
    Skip { forward: bool },
    /// Follow the slider while the user drags it.
    ///
    /// Only the requested frame shows, without sound, and decoding stops
    /// there. If its keyframe is far before it, the keyframe shows first.
    ///
    /// A new request during a scrub waits until the current one has reached
    /// its frame, and only the latest request is kept. The picture can
    /// therefore follow a drag that is faster than the decoder. If the new
    /// position is a little ahead, decoding continues to it from the current
    /// one.
    Scrub,
    /// Go to the live edge of a live stream.
    ///
    /// The stream is opened again and starts at the first keyframe. The time
    /// in the command is the position before the seek.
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
    shared: &'a Arc<Shared>,
    name: &'a str,
    serial: u64,
    /// After a seek, output before this time is decoded but thrown away.
    seek_target: Option<f64>,
    /// The timestamp of the frame the last seek goes to, where it goes to
    /// one (`SeekMode::Frame`): those before it are thrown away, whenever
    /// they end.
    seek_frame: Option<i64>,
    /// The demux thread has said where the last seek landed, so its packets
    /// can be decoded.
    settled: bool,
    /// The last seek is a scrub (`SeekMode::Scrub`).
    scrub: bool,
    /// It's a live stream, which comes no faster than it plays.
    live: bool,
    /// Timestamp of the start of the media, subtracted from every frame.
    /// Taken from the first packet when the container doesn't say, or 0 if a
    /// seek comes before that packet (`seek_to`).
    start_offset: Option<f64>,
    /// Whether the captions found wait to be numbered, as tracks, until
    /// the subtitles are picked: after the subtitle files beside it, which
    /// may not be found yet, so they're numbered the same each time.
    captions_wait: bool,
    /// A scrub far past the keyframe it decodes from shows that first
    /// (`VideoFrame::lead`): a player's, not a preview's, which shows it
    /// as it goes.
    leads: bool,
    /// Frames decoded on the GPU are made into pictures on a thread of
    /// their own, the next decoding meanwhile: a player's on macOS, not a
    /// preview's nor prefetching's, which make one at a time.
    converts_apart: bool,
}

impl<'a> Session<'a> {
    /// Another track of `kind` is decoded from now on. Its timestamps aren't
    /// those of the frame the last seek went to.
    fn switches(&mut self, kind: TrackKind) {
        if kind == TrackKind::Video {
            self.seek_frame = None;
        }
    }

    /// For making pictures apart from the decoder thread, for the seek
    /// `serial`: for logging, and tests' hooks.
    fn apart(shared: &'a Arc<Shared>, name: &'a str, serial: u64) -> Self {
        Self {
            shared,
            name,
            serial,
            seek_target: None,
            seek_frame: None,
            settled: true,
            scrub: false,
            live: false,
            start_offset: None,
            captions_wait: false,
            leads: false,
            converts_apart: false,
        }
    }

    fn start_offset(&self) -> f64 {
        self.start_offset.unwrap_or(0.0)
    }
}

/// Downloads the small file at `url`, such as a playlist.
///
/// If there is a `certificate`, in PEM format, the server must prove its
/// identity with it. Returns `None` if the file has more than `limit` bytes.
/// This blocks until the network answers or the usual timeout of a stream
/// ends.
///
/// # Errors
///
/// Returns an error if the file cannot be read.
pub fn fetch_small(
    url: &str,
    certificate: Option<&str>,
    limit: usize,
) -> Result<Option<fetch::Fetched>> {
    let options = ffmpeg_safe::network_options();
    fetch::fetch(url, certificate, options, limit, || false)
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
    /// Where its last packet ends, in seconds, when the file says: as a
    /// Matroska track's `DURATION` tag has it, or else as its start and
    /// length in its container.
    end: Option<f64>,
    /// For video, the shape of its pixels, where its container gives it.
    aspect: Option<Rational>,
    /// For video, how it covers a sphere, where its file says.
    immersive: Immersive,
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
            end: demux::stream_end(stream),
            aspect: ffmpeg_safe::container_aspect(stream),
            immersive: Immersive::of(&parameters),
        }
    }

    /// As finding a video's enhancement layer takes it.
    fn as_layer(&self) -> enhancement::Stream<'_> {
        enhancement::Stream {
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

fn run(
    source: &Source,
    shared: &Arc<Shared>,
    options: DecodeOptions,
    wanted: &Wanted,
    commands: &Receiver<Command>,
    place: frame_cache::Place,
) -> Result<()> {
    // The subtitle files beside it are looked for, and opened, while it
    // opens and plays, and those added to it before: each can take a
    // while. Its own sound and picture don't wait for them, unless a file
    // was added for its sound, which may be the one to play.
    let looking = look_for_files(source, &wanted.added, shared);
    let reads_on = Arc::new(AtomicBool::new(false));
    let stop = interrupt(shared, &reads_on);
    let (input, switching) = open_playing(source, &options, shared, stop)?;
    let name = source.name();
    let mut tracks: Vec<Track> = input.streams().filter_map(|s| Track::of(&s)).collect();
    loudness::tag_only_track(&input, &mut tracks);
    let mut decoders = Decoders::new(&input, options.clone(), source, place);
    let looking = match looking {
        Some(looking) if waits_for_files(&wanted.added) => {
            let found = found(&looking, || shared.stopped())?;
            add_files(found, &mut tracks, &mut decoders);
            None
        }
        looking => looking.map(|found| {
            let pick_by = shared.time().now() + PICK_WAIT;
            Looking::new(found, wanted.clone(), tracks.clone(), pick_by)
        }),
    };
    shared.number_tracks_from(decoders.streams.len() + decoders.files.len());

    let mut cover = open_best_video(&input, &mut decoders, &options, (source, shared.time()));
    let audio = wanted.audio_track(&tracks);
    // Another file's sound plays once there's a demux thread to read
    // along with: its own, or none, till then.
    let sound_file = audio.filter(|&index| decoders.file(index, TrackKind::Audio).is_some());
    let own = audio.filter(|_| sound_file.is_none());
    open_audio(&input, own, &mut decoders, shared, source)?;
    if decoders.video.is_none() && decoders.audio.is_none() {
        bail!("no playable audio or video streams");
    }
    // Picked once the files it's looking for are found, if it is.
    if looking.is_none() {
        let audio = decoders.selected(TrackKind::Audio);
        start_subtitles(
            wanted.subtitle_track(&tracks, audio),
            &mut decoders,
            shared,
            &name,
        );
    }

    // A live stream's time starts where it was opened, not where what its
    // server keeps does: taken from its first packet.
    let live = source.is_network() && input.duration() <= 0;
    let start_offset = media_start(&decoders).filter(|_| !live);
    let recorder = recorder(&input, &decoders, live, &options, shared, &name);
    let whole = !live && source.is_network() && !ffmpeg_safe::can_seek(&input);
    // Read by the recording's thread alone from now on, or never opened again
    // for a seek near by.
    reads_on.store(recorder.is_some() || whole, Ordering::Relaxed);
    let mut info = media_info(source, &input, &decoders, tracks, start_offset);
    info.seeks_back |= recorder.is_some();
    if let Some(measured) = wanted.measured {
        info.measured(measured);
    }
    // Before it's known: its previews need both.
    shared.set_start_offset(start_offset);
    let partway = (switching.as_ref()).and_then(|switching| switching.partway);
    shared.opened(info, partway);
    shared.hooks().known(source);
    // Sound with no picture FFmpeg reads shows one in its tags that FFmpeg
    // passes over, else the one kept beside it. Video has none. Looked for
    // only now, on a thread of its own: whoever sees its cover known, found
    // or not, sees what the file holds too.
    if cover.is_none() && decoders.video.is_none() {
        let mp4 = cover_tag::is_mp4(input.format().name());
        cover_file::show(source, shared, options, mp4);
    } else if cover.is_none() {
        shared.found_cover(None);
    }
    if let Some(audio) = &mut decoders.audio {
        audio.due_from_the_start = start_offset.is_some();
    }
    if looking.is_none() {
        shared.settle_subtitles();
    }

    // Before any seek, as one apart is. The player may have asked for one by
    // now, which is taken as it's told of: numbered as that here, what's
    // decoded till then would count as that one's.
    let mut session = Session {
        live,
        start_offset,
        captions_wait: looking.is_some(),
        leads: true,
        converts_apart: cfg!(target_os = "macos"),
        ..Session::apart(shared, &name, FIRST_SERIAL)
    };
    shared.reset_queues(session.serial);

    let feeding = match (recorder, switching) {
        (Some(recorder), _) => Feeding::Recorded(recorder),
        (None, Some(switching)) => Feeding::Switched(switching),
        (None, None) => Feeding::Opened { whole },
    };
    let demuxer = start_demuxer(
        input,
        feeding,
        source,
        &decoders,
        cover.as_ref(),
        session.serial,
        shared,
    )?;
    // Stops the demux thread however this function returns.
    let _demuxer_guard = StopOnDrop(demuxer.clone());
    if let Some(index) = sound_file {
        decoders.switch(TrackKind::Audio, Some(index), 0, &demuxer, shared, &session);
    }
    decoders.keep_video(0);

    decode_until_stopped(
        &mut session,
        shared,
        &mut decoders,
        (&mut cover, looking),
        &demuxer,
        commands,
    );
    Ok(())
}

/// Resting, it's woken by a seek, which decodes from where it goes, or else,
/// asked to wake, to play on from the frames queued. Following, it goes on
/// so, but for a seek.
fn wake_as(
    (seeks, wakes): (bool, bool),
    rest: &Rest,
    session: &Session,
    decoders: &mut Decoders,
    demuxer: &Demuxer,
) -> Result<()> {
    let shared = session.shared;
    if seeks {
        decoders.wake(demuxer, shared)
    } else if wakes && rest.is_resting() {
        let now = shared.clock().now();
        decoders.wake_on(demuxer, shared, now, session.start_offset())
    } else {
        Ok(())
    }
}

/// Decode what `demuxer` reads into `decoders`, and `cover`'s picture, as
/// `commands` say, until they stop: picking tracks, seeking and settling,
/// a packet for each queue with room, then waiting when nothing came of
/// it for as long as there's sound to play. The files `looking` finds are
/// added as they are, the subtitles to show picked then.
fn decode_until_stopped(
    session: &mut Session,
    shared: &Arc<Shared>,
    decoders: &mut Decoders,
    (cover, mut looking): (&mut Option<VideoDecoder>, Option<Looking>),
    demuxer: &Demuxer,
    commands: &Receiver<Command>,
) {
    let name = session.name;
    // How long it sleeps before it looks again, if it does: at most a
    // while, or till it's rung.
    let mut sleep: Option<Option<Duration>> = None;
    // A scrub, as `(time, serial)`, waiting for the one under way.
    let mut waiting: Option<(f64, u64)> = None;
    let mut rest = Rest::default();
    loop {
        if let Some(most) = sleep {
            shared.wait(most);
        }
        let Some(Received {
            seek,
            selects,
            timing,
            wake,
            stay_awake,
            join,
        }) = receive(commands)
        else {
            return;
        };
        if let Some((place, before)) = join {
            decoders.join(place, &before);
        }
        decoders.timing = timing.unwrap_or(decoders.timing);
        if let Some(awake) = stay_awake {
            rest.keep_awake(awake);
        }
        let told = seek.is_some() || !selects.is_empty() || wake;
        let asked = (seek.is_some(), wake);
        if let Err(err) = wake_as(asked, &rest, session, decoders, demuxer) {
            shared.fail(format!("couldn't decode the video again: {err:#}"));
            return;
        }
        if let Some(files) = &mut looking {
            files.note(&selects);
            if files.look(decoders, demuxer, shared, session) {
                looking = None;
            }
            // Captions found are numbered after the files, once the
            // subtitles are picked.
            if session.captions_wait && !looking.as_ref().is_some_and(Looking::picking) {
                session.captions_wait = false;
                list_captions(decoders, session);
            }
        }
        decoders.start = session.start_offset();
        shared.set_start_offset(session.start_offset);
        for select in selects {
            match select {
                Select::Track(kind, index, pick) => {
                    session.switches(kind);
                    decoders.switch(kind, index, pick, demuxer, shared, session);
                }
                Select::Forced(alone, pick) => {
                    decoders.show_forced(alone, pick, demuxer, shared, name);
                }
                Select::Whole(whole, pick) => {
                    decoders.read_whole(whole, pick, demuxer, shared, name);
                }
                Select::Add(tracks) => decoders.add(&tracks),
            }
        }
        match seek {
            Some((time, serial, SeekMode::Scrub)) if waits(session, decoders, demuxer, serial) => {
                waiting = Some((time, serial));
            }
            Some((time, serial, mode)) => {
                waiting = None;
                seek_to(session, decoders, demuxer, time, serial, mode);
            }
            None => {}
        }
        if let Some((time, serial)) = waiting.filter(|_| !scrubbing(session, decoders)) {
            waiting = None;
            seek_to(session, decoders, demuxer, time, serial, SeekMode::Scrub);
        }
        rest.woken(decoders, shared);
        settle(session, decoders, demuxer);

        // Decode a packet for each output queue that has room.
        let mut progressed = decode_video(session, decoders, demuxer);
        progressed |= decode_audio(session, decoders, demuxer);
        progressed |= decode_subtitles(session, decoders, demuxer);
        if let Some(c) = cover
            && !wants_sound(session, decoders)
            && let Some(packet) = demuxer.take_cover()
        {
            let coded = Arc::from(packet.data().unwrap_or_default());
            shared.found_cover(c.decode_still(&packet).map(|image| Found { image, coded }));
        }

        let done = !decoders.rests()
            && decoders.video.as_ref().is_none_or(|v| v.finished)
            && decoders.audio.as_ref().is_none_or(|a| a.finished);
        if done {
            shared.set_eof(session.serial);
        }

        let busy = told || progressed || waiting.is_some() || !session.settled;
        rest.note(busy, decoders, demuxer, shared);
        let picks_by = looking.as_ref().and_then(Looking::pick_by);
        sleep = (!progressed).then(|| sleep_for(busy, done, decoders, &rest, picks_by, shared));
    }
}

/// Whether there's sound to queue yet, before a cover, a big one of which
/// takes longer to decode than the first of the sound plays: a file plays
/// as soon as some is queued.
fn wants_sound(session: &Session, decoders: &Decoders) -> bool {
    !session.scrub
        && !session.shared.audio_ended()
        && (decoders.audio.as_ref()).is_some_and(|audio| !audio.finished && audio.has_room())
}

/// How long the decode thread sleeps, having done nothing, unless rung:
/// None till rung. `picks_by` is when it picks its subtitles, the files
/// beside it found or not, while it's yet to.
fn sleep_for(
    busy: bool,
    done: bool,
    decoders: &Decoders,
    rest: &Rest,
    picks_by: Option<Instant>,
    shared: &Shared,
) -> Option<Duration> {
    // Sound playing makes room as it goes, with nothing to ring.
    let sound_room = decoders
        .audio
        .as_ref()
        .filter(|a| !done && !a.finished)
        .and_then(AudioDecoder::until_room);
    // Paused with nothing to do, what it waits for rings it, but its rest
    // and the subtitles it picks once it's waited long enough for the files
    // beside it. Following another, that one's frames don't.
    let idle = !busy && !shared.plays() && decoders.following().is_none();
    match sound_room {
        _ if idle => [rest.due(shared), picks_by]
            .into_iter()
            .flatten()
            .min()
            .map(|due| due.saturating_duration_since(shared.time().now())),
        // A seek rings it, and following, the one it follows.
        _ if decoders.rests() && decoders.following().is_none() => Some(RESTING_WAIT),
        Some(room) => Some(room.min(IDLE_WAIT)),
        None => Some(IDLE_WAIT),
    }
}

/// The commands sent since the decode thread last looked.
struct Received {
    /// The latest seek, as `(time, serial, mode)`.
    seek: Option<(f64, u64, SeekMode)>,
    /// Each pick, in turn.
    selects: Vec<Select>,
    /// When the subtitles show from now on (`Command::Timing`).
    timing: Option<CueTiming>,
    /// Whether to wake where it rests (`Command::Wake`).
    wake: bool,
    /// Whether it never rests from now on (`Command::StayAwake`).
    stay_awake: Option<bool>,
    /// The cache to keep frames in from now on, and the one before
    /// (`Command::Join`): a player joins one once.
    join: Option<(frame_cache::Place, Joined)>,
}

/// A pick, with its number: of a track of a kind, or none, or of the
/// subtitles' forced events alone or not; or other files' tracks to pick
/// from.
enum Select {
    Track(TrackKind, Option<usize>, u64),
    Forced(bool, u64),
    Whole(bool, u64),
    Add(Vec<Track>),
}

/// Take the commands waiting, or `None` once the decode thread should stop.
/// Seeks are coalesced so dragging a slider only seeks to the latest spot.
fn receive(commands: &Receiver<Command>) -> Option<Received> {
    let mut seek = None;
    let mut selects = Vec::new();
    let mut timing = None;
    let mut wake = false;
    let mut stay_awake = None;
    let mut join = None;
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
                Command::Whole { whole, pick } => selects.push(Select::Whole(whole, pick)),
                Command::Add { tracks } => selects.push(Select::Add(tracks)),
                Command::Timing(times) => timing = Some(times),
                Command::Wake => wake = true,
                Command::StayAwake(awake) => stay_awake = Some(awake),
                Command::Join { place, before } => join = Some((place, before)),
            }
            command = match commands.try_recv() {
                Ok(next) => next,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return None,
            };
        }
    }
    Some(Received {
        seek,
        selects,
        timing,
        wake,
        stay_awake,
        join,
    })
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
    // A scrub that waited took its serial already, and what's queued with
    // it: the frame of the one before, on its way.
    let renewed = serial != session.serial;
    // As does one after a scrub that reached its frame: the player, a
    // scrub or more on, may not have taken it yet.
    let carries = scrub && session.scrub;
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
        // The first packet read from here on isn't the media's first, so it
        // doesn't say where that starts: a sound file resumed partway, whose
        // container doesn't either, starts at 0.
        if !session.live {
            session.start_offset.get_or_insert(0.0);
        }
        let target = ((time + session.start_offset()).max(0.0) * AV_TIME_BASE) as i64;
        demuxer.seek(Seek {
            target,
            serial,
            mode,
        });
        decoders.reset(time);
        session.settled = false;
    }
    if let Some(sound) = &decoders.sound_file
        && mode != SeekMode::Live
    {
        sound.seek(time, serial, mode);
    }
    session.serial = serial;
    // Where a live stream is now is known once it has landed.
    session.seek_target = (mode != SeekMode::Live).then_some(time);
    session.seek_frame = match mode {
        SeekMode::Frame { timestamp } => Some(timestamp),
        _ => None,
    };
    session.scrub = scrub;
    if renewed && carries {
        if let Some(v) = &decoders.video {
            v.converted();
        }
        shared.carry_frames_over(serial);
    } else if renewed {
        shared.reset_queues(serial);
    }
}

/// Whether a scrub under way, decoding to its frame, is still to get
/// there.
fn scrubbing(session: &Session, decoders: &Decoders) -> bool {
    session.scrub
        && session.settled
        && (decoders.video.as_ref()).is_some_and(|v| !v.reached && !v.finished)
}

/// Whether a scrub waits for the one under way to reach its frame, rather
/// than seeking now and throwing away what that decoded, or decoding on
/// and moving where it goes: so a drag faster than frames decode shows
/// some on its way. Waiting, it takes its `serial`, for the frames of the
/// one under way to show on its way (`VideoFrame::lead`).
fn waits(session: &mut Session, decoders: &mut Decoders, demuxer: &Demuxer, serial: u64) -> bool {
    if !scrubbing(session, decoders) || !demuxer.renumber(serial) {
        return false;
    }
    session.serial = serial;
    if let Some(v) = &mut decoders.video {
        v.converted();
        v.be_waited_for();
    }
    session.shared.renumber_frames(serial);
    true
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
            decoders.seek_subtitles(time);
            // A sound file's sound goes from there too.
            if let Some(sound) = &decoders.sound_file {
                sound.seek(time, session.serial, SeekMode::Exact);
            }
        }
    }
}

/// Decode a video packet if the frames queued have room; a scrub stops at
/// the frame asked for. Says whether it got anywhere.
fn decode_video(session: &mut Session, decoders: &mut Decoders, demuxer: &Demuxer) -> bool {
    if let Some(following) = decoders.following() {
        return follow_on(session, decoders, demuxer, following);
    }
    if follow(session, decoders, demuxer) {
        return true;
    }
    let shared = session.shared;
    let mut progressed = false;
    let mut waits = false;
    // The frames of runs decoded on two decoders, in turn, as they come.
    if session.settled
        && let Some(v) = &mut decoders.video
    {
        progressed |= v.pump(session);
    }
    // Woken after resting, it decodes on to past the frames queued then,
    // queuing none of those, whether there's room or not.
    let video_room = session.settled
        && decoders.video.as_ref().is_some_and(|v| {
            !v.finished && !(session.scrub && v.reached) && (v.takes(shared) || v.skip_to.is_some())
        });
    if video_room && let Some(v) = &mut decoders.video {
        // Played faster than its frames decode, the frame out last due
        // already, the packets before a keyframe due by the time its frame
        // would come out are passed over, their frames all late: the
        // picture keeps up with the clock, going on from there. Not again
        // till a frame of that keyframe's out.
        let clock = shared.clock();
        if !session.scrub
            && clock.runs_fast()
            && v.may_pass(clock.now())
            && demuxer.pass_to_keyframe(
                session.serial,
                clock.after(v.latency()) + session.start_offset(),
            )
        {
            v.pass_to_keyframe();
        }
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
                    let mut decoded = Vec::new();
                    captions.finish(decoder, session.start_offset(), |cue| decoded.push(cue));
                    shared.queue_cues(decoded, decoders.subtitle_pick);
                }
                progressed = true;
            }
            Next::Later => {
                v.converted();
                if v.all_out() {
                    shared.set_video_ended(session.serial);
                }
            }
            Next::Wait => waits = true,
        }
    }
    shared.set_picture_waits(waits);
    progressed
}

/// Playing behind another player of the file that decodes in front of it,
/// at the speed it plays, show the frames that one keeps rather than decode
/// them too: the next, kept, queued, its own decoder let go of
/// (`Decoders::follow`). Says whether it did.
fn follow(session: &Session, decoders: &mut Decoders, demuxer: &Demuxer) -> bool {
    let shared = session.shared;
    let clock = shared.clock();
    let frame_cache::Place { cache, taker } = decoders.place.clone();
    if !session.settled
        || session.scrub
        || !clock.is_running()
        || !cache.shared()
        || decoders.plays_captions()
    {
        return false;
    }
    let Some(v) = decoders.video.as_ref().filter(|v| v.may_follow(shared)) else {
        return false;
    };
    // After the frame out of its decoder last, queued, or made apart, or
    // else the frame queued last.
    let after = v.position().or_else(|| shared.queued_until());
    let Some(after) = after.filter(|_| shared.queues_for(session.serial)) else {
        return false;
    };
    let follower = Follow {
        taker,
        made: v.made(),
        seek: session.serial,
        now: clock.now(),
        rate: clock.rate(),
        after,
        following: false,
    };
    let Followed::Frame(found) = cache.follow(follower, after + v.frame_duration) else {
        return false;
    };
    v.converted();
    let pts = found.pts;
    shared.push_frame(found.shown(session.serial));
    shared.hooks().followed();
    decoders.follow(demuxer, shared, pts);
    true
}

/// Following another player of the file, queue the next frame kept, as
/// there's room, while one plays in front of it. While the one decoding in
/// front is level with it, wait for that one, with more than a frame
/// queued. Else decode on from the frame queued last (`Decoders::wake_on`).
/// Says whether it got anywhere.
fn follow_on(
    session: &Session,
    decoders: &mut Decoders,
    demuxer: &Demuxer,
    (follows, pick, after): (Follows, u64, f64),
) -> bool {
    let shared = session.shared;
    if shared.queued_frames() >= follows.most {
        return false;
    }
    let clock = shared.clock();
    let now = clock.now();
    if !decoders.plays_captions() {
        let frame_cache::Place { cache, taker } = decoders.place.clone();
        let follower = Follow {
            taker,
            made: Made {
                pick,
                look: decoders.options.tone.look(),
            },
            seek: session.serial,
            now,
            rate: clock.rate(),
            after,
            following: true,
        };
        match cache.follow(follower, after + follows.frame_duration) {
            Followed::Frame(found) => {
                decoders.followed(found.pts);
                shared.push_frame(found.shown(session.serial));
                shared.hooks().followed();
                return true;
            }
            Followed::Coming if after - now > follows.frame_duration => return false,
            _ => {}
        }
    }
    if let Err(err) = decoders.wake_on(demuxer, shared, now, session.start_offset()) {
        shared.fail(format!("couldn't decode the video again: {err:#}"));
    }
    true
}

/// Read a packet of the video for the captions it carries: their track,
/// once one does, and their cues, while they play.
fn read_captions(packet: &ffmpeg::Packet, decoders: &mut Decoders, session: &Session) {
    let Some(captions) = decoders
        .captions
        .as_mut()
        .filter(|captions| captions.video == packet.stream())
    else {
        return;
    };
    // It decodes them if they're what's playing.
    let decoder = decoders.subtitle.as_mut();
    let mut decoded = Vec::new();
    captions.read(packet, decoder, session.start_offset(), |cue| {
        decoded.push(cue)
    });
    (session.shared).queue_cues(decoded, decoders.subtitle_pick);
    if !session.captions_wait {
        list_captions(decoders, session);
    }
}

/// Number and list the kinds of captions found, as tracks.
fn list_captions(decoders: &mut Decoders, session: &Session) {
    let Some(captions) = decoders.captions.as_mut() else {
        return;
    };
    while let Some((index, kind)) = captions.number(|| session.shared.number_track()) {
        let track = Track::captions(index, captions.video, kind);
        session.shared.found_tracks(vec![track]);
    }
}

/// Decode an audio packet if the sound queued has room; a scrub is silent.
/// Says whether it got anywhere.
fn decode_audio(session: &mut Session, decoders: &mut Decoders, demuxer: &Demuxer) -> bool {
    // A sound file's sound comes from what reads it.
    let demuxer = decoders
        .sound_file
        .as_ref()
        .map_or(demuxer, |sound| &sound.demuxer);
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
                if !a.from_file {
                    session.start_offset = session
                        .start_offset
                        .or_else(|| packet_time(&packet, a.time_base));
                }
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
/// Those decoded at once are queued at once. Says whether any were.
fn decode_subtitles(session: &Session, decoders: &mut Decoders, demuxer: &Demuxer) -> bool {
    let shared = session.shared;
    let mut progressed = decoders.take_read(demuxer, shared, session.name);
    if let Some(s) = &mut decoders.subtitle
        && session.settled
    {
        let mut decoded = Vec::new();
        match &mut decoders.subtitle_file {
            Some(file) => {
                let now = shared.clock().now();
                let until = decoders.timing.cue_time(now) + SUBTITLE_FILE_AHEAD;
                // A file's times start with the video's; the video's own,
                // read whole, where the media starts in it.
                let start = file.start();
                while let Some(due) = file.next(until) {
                    progressed = true;
                    due.cues(s, start, |cue| decoded.push(cue));
                }
            }
            None => {
                while let Next::Packet(packet) = demuxer.pop(TrackKind::Subtitle, session.serial) {
                    progressed = true;
                    s.decode(&packet, session.start_offset(), |cue| decoded.push(cue));
                }
            }
        }
        // Those over before a seek's target are kept too, for going back.
        shared.queue_cues(decoded, decoders.subtitle_pick);
    }
    progressed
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

#[cfg(all(test, target_os = "macos"))]
#[path = "bench/pool.rs"]
mod bench;
#[cfg(all(test, target_os = "macos"))]
#[path = "bench/scenarios.rs"]
mod scenarios;
