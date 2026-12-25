//! Demuxing and decoding for one file or stream.
//!
//! Each player gets two threads. The demux thread reads compressed packets
//! ahead into one queue per stream: about a second for files, and up to
//! `STREAM_READ_AHEAD` for network streams so a slow or bursty connection
//! doesn't stall playback. The decode thread turns those packets into a small
//! queue of display-ready video frames and keeps the player's audio source
//! topped up with resampled stereo `f32`. Frames are BGRA images, except on
//! macOS, where those decoded in hardware stay on the GPU and HDR and SDR
//! 4:2:0 ones decoded in software are copied to it (`videotoolbox`), and on
//! Linux, where most are handed over as their Y'CbCr planes for the GPU to
//! convert (`yuv`). HDR frames that become images are tone mapped for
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
mod captions;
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
pub mod pool;
mod prefetch;
pub mod preview;
mod segments;
mod shared;
mod sound_file;
mod splice;
mod timeshift;
mod versions;
mod video;

use std::fmt::Display;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use ffmpeg::{Rational, codec, media};
use ffmpeg_next as ffmpeg;
use subtitles::Cue;
use subtitles::captions::Cea708;

pub use convert::output_size;
pub(super) use convert::{convert_pixels, set_aspect, set_colors, set_colorspace};
pub(crate) use demux::EXACT_SKIP;
#[cfg(any(test, feature = "testing"))]
pub use demux::hooks::PANICS_IN_DEMUX;
pub use downloads::Downloads;
pub(crate) use open::open_file;
pub use open::{Listed, OpenedAgain, Place, open_again, open_input};
pub(super) use open::{best_video, chapters};
pub use prefetch::{Around, Prefetch};
pub use preview::{Preview, Previewed, Previewing, Thumbnail};
pub(crate) use shared::FIRST_SERIAL;
use shared::Found;
#[cfg(any(test, feature = "testing"))]
pub use shared::hooks::{HELD_COVERS, HELD_KNOWN};
pub use shared::{Shared, VideoFrame};
pub(super) use video::{Threading, open_video, thread_count};

use self::hooks::Hooks as _;
use super::chapters::Chapters;
use super::details::{AudioDetails, ContainerDetails, VideoDetails};
use super::filtering::SharedFilters;
use super::frame_cache::{self, Follow, Followed, Made};
use super::orientation::Orientation;
use super::picking::Wanted;
use super::picture::{Look, SharedTone};
use super::source::Source;
use super::tags::Tags;
use super::tracks::{Track, TrackKind};
use audio::AudioDecoder;
use decoders::{Decoders, Follows};
use demux::{Demuxer, Next, StopOnDrop, packet_time};
use open::{
    Feeding, Looking, add_files, found, interrupt, look_for_files, media_info, media_start,
    open_audio, open_best_video, open_playing, recorder, start_demuxer, start_subtitles,
    waits_for_files,
};
use shared::Idle;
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
    /// Play the tracks of other files too, numbered already
    /// (`Shared::add_tracks`): subtitle and sound files added to it.
    Add {
        tracks: Vec<Track>,
    },
    /// Show the subtitles playing's forced events alone, or all of them:
    /// they start again with the packets kept of them.
    Forced {
        alone: bool,
        /// Its number, as `Shared::select_forced` gave it.
        pick: u64,
    },
    /// Play the video's own subtitles read whole, as a file's are, or as
    /// the demuxer reads them: to show sooner than their packets come, as
    /// those timed for another frame rate do.
    Whole {
        whole: bool,
        /// Its number, as `Shared::select_whole` gave it.
        pick: u64,
    },
    /// Open the video decoder again where it rests, paused, to play on
    /// from the frames queued (`Decoders::wake_on`), as the player is to
    /// play or step.
    Wake,
    Stop,
}

#[derive(Clone, Debug, Default, PartialEq)]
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
    pub tags: Tags,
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
    pub chapters: Chapters,
    /// Where the media starts in the file, in its timestamps: what its
    /// tracks' times are taken from.
    pub start: f64,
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

/// Decode `source` on a thread of its own, filtering its frames as its
/// block's `filters` say and converting its pictures as its `tone` says.
pub fn spawn(
    source: Source,
    shared: Arc<Shared>,
    options: DecodeOptions,
    wanted: Wanted,
    commands: Receiver<Command>,
    (tone, filters): (SharedTone, SharedFilters),
) {
    let name = source.name();
    let told = shared.clone();
    let spawned = thread::Builder::new()
        .name(::decoders::thread_name("decode", &name))
        .spawn(move || {
            tone.follow();
            filters.follow();
            // What tells its file apart is read here, as reading it may
            // wait on the file's disk.
            let limit = options.max_short_side;
            shared
                .place()
                .join(|| frame_cache::file_key(&source, limit));
            guarded(&shared, &source, || {
                run(&source, &shared, options, &wanted, &commands)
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
        Err(panic) => format!(
            "the decoder stopped: {}",
            ::decoders::panic_message(&*panic)
        ),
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
    /// On the frame asked for, however much has to be decoded to get there.
    Exact,
    /// A skip by some seconds, forward or back: on the frame asked for when
    /// a keyframe is near before it, else on the nearest keyframe its way,
    /// which shows at once.
    Skip { forward: bool },
    /// The slider being dragged: on the frame asked for, which alone
    /// shows, and nothing after it, with no sound; far past the keyframe
    /// it decodes from, that keyframe first. One while the scrub under way
    /// is still to reach its frame waits for that frame, the latest
    /// waiting going next, so the picture follows a drag faster than
    /// frames decode; then one a little ahead of the frame decoded last
    /// decodes on from there.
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
    shared: &'a Arc<Shared>,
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
    /// For making pictures apart from the decoder thread, for the seek
    /// `serial`: for logging, and tests' hooks.
    fn apart(shared: &'a Arc<Shared>, name: &'a str, serial: u64) -> Self {
        Self {
            shared,
            name,
            serial,
            seek_target: None,
            settled: true,
            scrub: false,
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

/// The small file at `url`, such as a playlist, read whole as a stream is
/// read; `None` if it holds more than `limit` bytes. Waits on the network
/// as long as a stream would.
pub fn fetch_small(url: &str, limit: usize) -> Result<Option<fetch::Fetched>> {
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
    /// Where its last packet ends, in seconds, when the file says: as a
    /// Matroska track's `DURATION` tag has it, or else as its start and
    /// length in its container.
    end: Option<f64>,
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
            end: demux::stream_end(stream),
            aspect: ffmpeg_safe::container_aspect(stream),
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
) -> Result<()> {
    // The subtitle files beside it are looked for, and opened, while it
    // opens and plays, and those added to it before: each can take a
    // while. Its own sound and picture don't wait for them, unless a file
    // was added for its sound, which may be the one to play.
    let looking = look_for_files(source, &wanted.added, shared);
    let recorded = Arc::new(AtomicBool::new(false));
    let stop = interrupt(shared, &recorded);
    let (input, switching) = open_playing(source, options.max_short_side, shared, stop)?;
    let name = source.name();
    let mut tracks: Vec<Track> = input.streams().filter_map(|s| Track::of(&s)).collect();
    let mut decoders = Decoders::new(&input, options, source);
    let looking = match looking {
        Some(looking) if waits_for_files(&wanted.added) => {
            let found = found(&looking, || shared.stopped())?;
            add_files(found, &mut tracks, &mut decoders);
            None
        }
        looking => looking.map(|found| Looking::new(found, wanted.clone(), shared.time().now())),
    };
    shared.number_tracks_from(decoders.streams.len() + decoders.files.len());

    let mut cover = open_best_video(&input, &mut decoders, options, (source, shared.time()));
    let audio = wanted.audio_track(&tracks);
    // Another file's sound plays once there's a demux thread to read
    // along with: its own, or none, till then.
    let sound_file = audio.filter(|&index| decoders.file(index, TrackKind::Audio).is_some());
    let own = audio.filter(|_| sound_file.is_none());
    open_audio(&input, own, &mut decoders, shared, source)?;
    if decoders.video.is_none() && decoders.audio.is_none() {
        bail!("no playable audio or video streams");
    }
    // Sound with no picture FFmpeg reads shows one in its tags that FFmpeg
    // passes over, else the one kept beside it. Video has none.
    if cover.is_none() && decoders.video.is_none() {
        let mp4 = cover_tag::is_mp4(input.format().name());
        cover_file::show(source, shared, options.max_short_side, mp4);
    } else if cover.is_none() {
        shared.found_cover(None);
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
    let recorder = recorder(&input, &decoders, live, options.live_recording, &name);
    // Read by the recording's thread alone from now on.
    recorded.store(recorder.is_some(), Ordering::Relaxed);
    let mut info = media_info(source, &input, &decoders, tracks, start_offset);
    info.seeks_back |= recorder.is_some();
    // Where it starts, before it's known: its previews need both.
    shared.set_start_offset(start_offset);
    shared.set_partway((switching.as_ref()).and_then(|switching| switching.partway));
    shared.set_info(info);
    shared.hooks().known(source);
    if let Some(audio) = &mut decoders.audio {
        audio.due_from_the_start = start_offset.is_some();
    }
    if looking.is_none() {
        shared.settle_subtitles();
    }

    let mut session = Session {
        shared,
        name: &name,
        serial: shared.serial(),
        seek_target: None,
        settled: true,
        scrub: false,
        start_offset,
        captions_wait: looking.is_some(),
        leads: true,
        converts_apart: cfg!(target_os = "macos"),
    };
    shared.reset_queues(session.serial);

    let feeding = match (recorder, switching) {
        (Some(recorder), _) => Feeding::Recorded(recorder),
        (None, Some(switching)) => Feeding::Switched(switching),
        (None, None) => Feeding::Opened,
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
    decoders.keep_video(0, shared);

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
            wake,
        }) = receive(commands)
        else {
            return;
        };
        let told = seek.is_some() || !selects.is_empty() || wake;
        // Resting, it's woken by a seek, which decodes from where it goes;
        // else to play on from the frames queued.
        let woken = match seek {
            Some(_) => decoders.wake(demuxer, shared),
            None if wake => {
                let now = shared.clock().now();
                decoders.wake_on(demuxer, shared, now, session.start_offset())
            }
            None => Ok(()),
        };
        if let Err(err) = woken {
            shared.fail(format!("couldn't decode the video again: {err:#}"));
            return;
        }
        if let Some(files) = &mut looking {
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

/// A paused player's decoder resting: since when it's had nothing to do,
/// and since when it's rested, while the frames kept stay.
#[derive(Default)]
struct Rest {
    still: Option<Instant>,
    rested: Option<Instant>,
    idle: Idle,
}

impl Rest {
    /// Paused with nothing to do, not `busy`, for a while, a file's video
    /// decoder rests till the player seeks, plays or steps, where it wakes
    /// quickly enough to play on from the frames queued meanwhile. Resting
    /// a while longer, the frames kept go too, but those queued: a seek
    /// decodes again from then on.
    fn note(&mut self, busy: bool, decoders: &mut Decoders, demuxer: &Demuxer, shared: &Shared) {
        let clock = shared.clock();
        let idle = !busy && !shared.plays();
        let busy = busy || !decoders.may_rest() || shared.plays();
        // Waking it decodes on to the frame queued last, those queued
        // playing meanwhile: however long, decoded to the end.
        let shown = clock.now();
        let until = shared.queued_until().unwrap_or(shown);
        let waking = decoders.wake_cost(until);
        let lasting = match waking {
            Some(Duration::ZERO) => Duration::MAX,
            _ => Duration::from_secs_f64((until - shown).max(0.0)),
        };
        let now = shared.time().now();
        if shared.rests_now(now, &mut self.still, busy, waking, lasting) {
            decoders.rest(demuxer);
            self.rested = Some(now);
        }
        if let Some(since) = self.rested
            && shared.rested_long(since, now)
        {
            self.rested = None;
            shared.place().close();
        }
        // Where it doesn't rest, they go all the same once it's been paused
        // with nothing to do as long.
        if shared.idle_long(&mut self.idle, idle, now) {
            shared.place().close();
        }
    }

    /// When it next does something by itself, paused with nothing to do:
    /// rests, lets the frames kept go, or, where it doesn't rest, lets them
    /// go all the same. None once it has all it will till it's busy.
    fn due(&self, shared: &Shared) -> Option<Instant> {
        let (after, pictures_after) = shared.rest_lengths();
        let rests = self.still.and_then(|still| still.checked_add(after));
        let rested = (self.rested).and_then(|rested| rested.checked_add(pictures_after));
        let let_go = (self.idle.since())
            .and_then(|since| since.checked_add(after.saturating_add(pictures_after)));
        [rests, rested, let_go].into_iter().flatten().min()
    }

    /// Its decoders woken, by a seek or a track picked, it's awake.
    fn woken(&mut self, decoders: &Decoders, shared: &Shared) {
        if decoders.rests() {
            return;
        }
        self.rested = None;
        if shared.is_resting() {
            shared.woke();
        }
    }
}

/// The commands sent since the decode thread last looked.
struct Received {
    /// The latest seek, as `(time, serial, mode)`.
    seek: Option<(f64, u64, SeekMode)>,
    /// Each pick, in turn.
    selects: Vec<Select>,
    /// Whether to wake where it rests (`Command::Wake`).
    wake: bool,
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
    let mut wake = false;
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
                Command::Wake => wake = true,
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
        wake,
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
    if let Some(sound) = &decoders.sound_file
        && mode != SeekMode::Live
    {
        sound.seek(time, serial, mode);
    }
    session.serial = serial;
    // Where a live stream is now is known once it has landed.
    session.seek_target = (mode != SeekMode::Live).then_some(time);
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
            if let Some(file) = &mut decoders.subtitle_file {
                file.seek(shared.subtitles().cue_time(time));
            }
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
                    queue_cues(decoded, session);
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
    let Some(cache) = shared.cache() else {
        return false;
    };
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
        taker: shared.taker(),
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
    if !decoders.plays_captions()
        && let Some(cache) = shared.cache()
    {
        let follower = Follow {
            taker: shared.taker(),
            made: Made {
                pick,
                look: Look::now(),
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
    queue_cues(decoded, session);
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
        session.shared.update_info(|info| info.tracks.push(track));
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
                let until = shared.subtitles().cue_time(now) + SUBTITLE_FILE_AHEAD;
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
        queue_cues(decoded, session);
    }
    progressed
}

/// Add cues decoded at once to those around the playhead. Those over
/// before a seek's target are kept too, for going back.
fn queue_cues(cues: Vec<Cue>, session: &Session) {
    if !cues.is_empty() {
        let now = session.shared.clock().now();
        session.shared.subtitles().queue(now, cues);
    }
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
