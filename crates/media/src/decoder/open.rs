//! Opens a file or stream for the decode thread.
//!
//! This includes the input itself, the subtitle files beside it, the tracks
//! that play first, and the information for the player. It also starts the
//! demux thread.

use std::ops::Deref;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use ffmpeg::format::stream::Disposition;
use ffmpeg::media;
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::DolbyVision;
use parking_lot::{Condvar, Mutex};

use super::audio::AudioDecoder;
use super::captions::VideoCaptions;
use super::decoders::Decoders;
use super::demux::{
    Cover, Demuxer, FILE_READ_AHEAD, Feed, Opened, PacketQueue, Packets, STREAM_READ_AHEAD, demux,
};
use super::downloads::Downloads;
use super::hooks::Hooks as _;
use super::ladder::{self, Ladder};
use super::versions::{Switching, Versions, says_independent};
use super::video::VideoDecoder;
use super::whole::Whole;
use super::{
    AV_TIME_BASE, DecodeOptions, MediaInfo, Partway, Select, Session, Shared, guarded, part,
    timeshift,
};
use crate::added::{Added, AddedKind};
use crate::certificates::Certificates;
use crate::chapters::Chapter;
use crate::clock::Time;
use crate::details::{AudioDetails, ContainerDetails, VideoDetails};
use crate::external;
use crate::picking::{Showing, Wanted};
use crate::source::Source;
use crate::tags::Tags;
use crate::tracks::{Track, TrackKind};

/// How often waiting for the subtitle files beside a file checks it's
/// still open: a share that's stopped answering may keep them for ever.
const SUBTITLE_FILES_WAIT: Duration = Duration::from_millis(50);
/// How long the subtitles to show are picked within, the subtitle files
/// beside it found or not, as they may be those to show: as long as a
/// share may take to answer, though one may never.
pub(super) const PICK_WAIT: Duration = Duration::from_secs(5);

/// Opens a file or stream.
///
/// An HLS stream offers its content in several variants. This opens the best
/// variant that fits into `max_short_side`, the limit for the shorter side in
/// pixels. If that one does not open, it tries the next best. The input stays
/// in the variant that opened. For other sources, `max_short_side` has no
/// effect.
///
/// If `certificates` has one for a URL, the server there must prove its
/// identity with it. Network reads end early when `stop` returns `true`.
///
/// # Errors
///
/// Returns an error if the source cannot be opened, or if `stop` ends the
/// attempt.
pub fn open_input(
    source: &Source,
    certificates: &Certificates,
    max_short_side: Option<u32>,
    stop: impl Fn() -> bool + Clone + Send + Sync + 'static,
) -> Result<ffmpeg::format::context::Input> {
    let options = ffmpeg::Dictionary::new();
    opened(source, certificates, max_short_side, stop, options)
}

/// Open the file at `path` whole, as `open_input` does: an HLS playlist
/// read by Plays, any other file by FFmpeg with `options`.
pub(crate) fn open_file(
    path: &Path,
    options: ffmpeg::Dictionary<'static>,
) -> Result<ffmpeg::format::context::Input> {
    let (source, none) = (Source::File(path.to_owned()), Certificates::default());
    opened(&source, &none, None, || false, options)
}

/// `open_input`'s, opening what isn't HLS with `options`.
fn opened(
    source: &Source,
    certificates: &Certificates,
    max_short_side: Option<u32>,
    stop: impl Fn() -> bool + Clone + Send + Sync + 'static,
    options: ffmpeg::Dictionary<'static>,
) -> Result<ffmpeg::format::context::Input> {
    let Some((master, reach)) = ladder::read(source, certificates, stop.clone())? else {
        return open(source, certificates, stop, options);
    };
    let ladders = ladder::ladders(&master, reach, max_short_side, false);
    let opens =
        |ladder| Switching::open_alone(source, certificates, ladder, None, None, stop.clone());
    Ok(open_ladders(source, ladders, &stop, opens)?.into_input())
}

/// The position to read an HLS stream from, in seconds from its start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// The position for the video, and for everything in the same segments.
    pub picture: f64,
    /// The position for audio and subtitles that have their own segments.
    pub sound: f64,
}

/// The segments of an HLS stream, as its playlist lists them.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    /// The start of each segment, in seconds from the start of the stream.
    pub starts: Vec<f64>,
    /// Whether the playlist says that each segment starts with a keyframe.
    pub independent: bool,
}

/// A source that was opened to be cast.
pub struct OpenedAgain {
    /// The open input.
    pub input: ffmpeg::format::context::Input,
    /// The segments of the stream.
    ///
    /// This is known only for an HLS stream that has an end and continuous
    /// timestamps.
    pub listed: Option<Listed>,
    /// Whether the input starts at the requested position. If it is `false`,
    /// it starts at the beginning.
    pub placed: bool,
}

/// Opens a file or stream in its best version, for a source that is opened
/// many times.
///
/// The stream server uses this for media that Plays casts. The downloaded
/// parts of an HLS stream are kept in `downloads`, so that the next call can
/// use them.
///
/// `from` is the position to start at. It applies only to an HLS stream that
/// has an end, and no earlier segment is then read. Other sources start at the
/// beginning. The `certificates` are those of [`open_input`]. Network reads
/// end early when `stop` returns `true`.
///
/// # Errors
///
/// Returns an error if the source cannot be opened, or if `stop` ends the
/// attempt.
pub fn open_again(
    source: &Source,
    certificates: &Certificates,
    from: Option<Place>,
    downloads: &Arc<Downloads>,
    stop: impl Fn() -> bool + Clone + Send + Sync + 'static,
) -> Result<OpenedAgain> {
    let Some((master, reach)) = ladder::read(source, certificates, stop.clone())? else {
        let options = ffmpeg::Dictionary::new();
        return Ok(OpenedAgain {
            input: open(source, certificates, stop, options)?,
            listed: None,
            placed: false,
        });
    };
    let ladders = ladder::ladders(&master, reach, None, false);
    let opens = |ladder| {
        let downloads = Some(Arc::clone(downloads));
        Switching::open_alone(source, certificates, ladder, downloads, from, stop.clone())
    };
    let switching = open_ladders(source, ladders, &stop, opens)?;
    Ok(OpenedAgain {
        listed: switching.listed(says_independent(&master.tags)),
        placed: from.is_some() && switching.ends(),
        input: switching.into_input(),
    })
}

/// What was opened to play.
pub(super) enum Playing {
    /// An HLS stream, with what switches it between its versions.
    Switching(Box<Switching>),
    /// Anything else.
    Input(ffmpeg::format::context::Input),
}

impl Deref for Playing {
    type Target = ffmpeg::format::context::Input;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Switching(switching) => switching,
            Self::Input(input) => input,
        }
    }
}

impl Playing {
    /// Where the stream asks to start, if it does.
    pub fn partway(&self) -> Option<Partway> {
        match self {
            Self::Switching(switching) => switching.partway,
            Self::Input(_) => None,
        }
    }

    /// The input alone, which no longer switches.
    fn into_input(self) -> ffmpeg::format::context::Input {
        match self {
            Self::Switching(switching) => switching.into_input(),
            Self::Input(input) => input,
        }
    }
}

/// Open the file or stream to play, as `open_input` does: an HLS stream
/// with what switches it between its versions as it plays (`versions`),
/// its network reads giving up as `shared` says.
pub(super) fn open_playing(
    source: &Source,
    options: &DecodeOptions,
    shared: &Arc<Shared>,
    stop: impl Fn() -> bool + Clone + Send + Sync + 'static,
) -> Result<Playing> {
    let certificates = &options.certificates;
    shared.hooks().opening(source);
    let Some((master, reach)) = ladder::read(source, certificates, stop.clone())? else {
        let options = ffmpeg::Dictionary::new();
        return Ok(Playing::Input(open(source, certificates, stop, options)?));
    };
    let ladders = ladder::ladders(&master, reach, options.max_short_side, true);
    let opens = |ladder| Switching::open(source, certificates, ladder, shared);
    let switching = open_ladders(source, ladders, &stop, opens)?;
    Ok(Playing::Switching(Box::new(switching)))
}

/// The first of `ladders` that `opens` opens, tried in turn: an error
/// naming why each would not, or why the one tried as `stop` said to stop
/// would not.
pub(super) fn open_ladders(
    source: &Source,
    ladders: Vec<Ladder>,
    stop: &impl Fn() -> bool,
    opens: impl Fn(Ladder) -> Result<Switching>,
) -> Result<Switching> {
    if ladders.is_empty() {
        bail!("{source} lists no version Plays reaches from it");
    }
    let mut failed = Vec::new();
    for ladder in ladders {
        let version = &ladder.versions[ladder.start];
        let named = format!("{} of {} bit/s", version.playlist, version.bandwidth);
        match opens(ladder) {
            Ok(opened) => return Ok(opened),
            Err(err) if stop() => return Err(err),
            Err(err) => {
                log::warn!("{source}: {named} won't open, so the next is tried: {err:#}");
                failed.push(format!("{named}: {err:#}"));
            }
        }
    }
    bail!("no version of {source} opens: {}", failed.join("; "))
}

/// Open `source`: a file with `options`, and a stream whose server proves
/// itself with one of the `certificates` where it's there.
pub(super) fn open(
    source: &Source,
    certificates: &Certificates,
    stop: impl Fn() -> bool + Send + 'static,
    options: ffmpeg::Dictionary<'static>,
) -> Result<ffmpeg::format::context::Input> {
    match source {
        Source::Url(url) => ffmpeg_safe::input_stream(url, certificates.of(url), stop),
        // Reaching only files, as what a file names isn't followed elsewhere.
        Source::File(path) => ffmpeg_safe::input_file_with(path, stop, options),
    }
    .with_context(|| format!("could not open {source}"))
}

/// Look for the subtitle files beside a file, and open the files `added`
/// to it before, on a thread of their own, which says what it found: their
/// tracks, in turn; and rings `shared` once it has.
pub(super) fn look_for_files(
    source: &Source,
    added: &[Added],
    shared: &Arc<Shared>,
) -> Option<Receiver<Vec<Track>>> {
    let video = match source {
        Source::File(path) => Some(path.clone()),
        Source::Url(_) if added.is_empty() => return None,
        Source::Url(_) => None,
    };
    let added = added.to_vec();
    let (found, finding) = std::sync::mpsc::sync_channel(1);
    let shared = Arc::clone(shared);
    let looking = shared.hooks().looking_for_files();
    thread::Builder::new()
        .name("subtitle files".into())
        .spawn(move || {
            shared.hooks().looking_here();
            let mut tracks = video.as_deref().map(external::tracks).unwrap_or_default();
            for added in &added {
                tracks.extend(added.tracks(video.as_deref()));
            }
            found.send(tracks).ok();
            drop(looking);
            shared.ring();
        })
        .inspect_err(|err| log::warn!("{source}: not looking for subtitle files: {err}"))
        .ok()
        .map(|_| finding)
}

/// What `looking` finds, none if it failed; or an error once it's
/// `stopped` first, the search left to end alone, as it may not.
pub(super) fn found<T>(looking: &Receiver<T>, stopped: impl Fn() -> bool) -> Result<Option<T>> {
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

/// Whether it waits for the files `added` to it before as it opens: where
/// one was added for its sound, which may be the sound to play.
pub(super) fn waits_for_files(added: &[Added]) -> bool {
    added.iter().any(|added| added.kind == AddedKind::Audio)
}

/// The subtitle files beside it, and those added to it before, looked for
/// while it plays (`look_for_files`): their tracks added after those it
/// has, and the subtitles to show picked as `wanted` says once they're
/// found, or once it's waited `PICK_WAIT` for them.
pub(super) struct Looking {
    found: Receiver<Vec<Track>>,
    /// Which to show: none once the user picked some, or how they show.
    wanted: Option<Wanted>,
    /// The tracks to pick from: its file's, and those of other files.
    tracks: Vec<Track>,
    /// When the subtitles are picked by, found or not; none once they are.
    pick_by: Option<Instant>,
}

impl Looking {
    /// For the tracks `found`, to pick from those and `tracks` by `pick_by`.
    pub(super) fn new(
        found: Receiver<Vec<Track>>,
        wanted: Wanted,
        tracks: Vec<Track>,
        pick_by: Instant,
    ) -> Self {
        Self {
            found,
            wanted: Some(wanted),
            tracks,
            pick_by: Some(pick_by),
        }
    }

    /// When it picks the subtitles to show by, found or not, while it's
    /// yet to.
    pub(super) fn pick_by(&self) -> Option<Instant> {
        self.pick_by
    }

    /// Whether the subtitles to show are yet to be picked.
    pub(super) fn picking(&self) -> bool {
        self.pick_by.is_some()
    }

    /// Go by what the user did, `selects`: the subtitles picked show, and
    /// the tracks added are there to pick from.
    pub(super) fn note(&mut self, selects: &[Select]) {
        for select in selects {
            match select {
                Select::Track(TrackKind::Subtitle, ..) | Select::Forced(..) | Select::Whole(..) => {
                    self.wanted = None
                }
                Select::Track(..) => {}
                Select::Add(tracks) => self.tracks.extend(tracks.iter().cloned()),
            }
        }
    }

    /// Add the tracks found, if they are, to those it has; and pick the
    /// subtitles to show once they are, or once it's waited long enough
    /// for them, as a pick of them plays: from the packets kept of them.
    /// Whether it's done looking.
    pub(super) fn look(
        &mut self,
        decoders: &mut Decoders,
        demuxer: &Demuxer,
        shared: &Arc<Shared>,
        session: &Session,
    ) -> bool {
        let name = session.name;
        let found = match self.found.try_recv() {
            Ok(found) => found,
            // It failed, finding nothing.
            Err(TryRecvError::Disconnected) => Vec::new(),
            Err(TryRecvError::Empty) => {
                if self.pick_by.is_some_and(|by| shared.time().now() >= by) {
                    log::info!(
                        "{name}: picking its subtitles before the subtitle files beside it are found"
                    );
                    self.pick(decoders, demuxer, shared, session);
                }
                return false;
            }
        };
        let mut found = found;
        found.retain(|track| track.file.is_some());
        for track in &mut found {
            track.index = shared.number_track();
        }
        decoders.add(&found);
        self.tracks.extend(found.iter().cloned());
        shared.found_tracks(found);
        if self.picking() {
            self.pick(decoders, demuxer, shared, session);
        }
        true
    }

    /// Show the subtitles `wanted` picks from those it has, unless others
    /// have been picked since it opened.
    fn pick(
        &mut self,
        decoders: &mut Decoders,
        demuxer: &Demuxer,
        shared: &Arc<Shared>,
        session: &Session,
    ) {
        self.pick_by = None;
        let audio = decoders.selected(TrackKind::Audio);
        let showing =
            (self.wanted.take()).and_then(|wanted| wanted.subtitle_track(&self.tracks, audio));
        if let Some(Showing { index, forced }) = showing {
            shared.hooks().picking(shared.time());
            let index = Some(index);
            decoders.switch(TrackKind::Subtitle, index, 0, demuxer, shared, session);
            if forced {
                decoders.show_forced(true, 0, demuxer, shared, session.name);
            }
        }
        shared.settle_subtitles();
    }
}

/// Add the tracks of other files `found`, the subtitle files beside it and
/// those added to it before, to its tracks, after its own streams.
pub(super) fn add_files(
    found: Option<Vec<Track>>,
    tracks: &mut Vec<Track>,
    decoders: &mut Decoders,
) {
    let mut found = found.unwrap_or_default();
    found.retain(|track| track.file.is_some());
    for track in &mut found {
        track.index = decoders.streams.len() + decoders.files.len();
        decoders.add(std::slice::from_ref(track));
    }
    tracks.extend(found);
}

/// The video stream of `input` that plays: FFmpeg's best, else its first,
/// but never Dolby Vision's enhancement layer, which plays with its base
/// layer. It may be a picture attached to the file, its cover.
pub(crate) fn best_video(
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
pub(super) fn open_best_video(
    input: &ffmpeg::format::context::Input,
    decoders: &mut Decoders,
    options: &DecodeOptions,
    (source, time): (&Source, &Time),
) -> Option<VideoDecoder> {
    let mut cover: Option<VideoDecoder> = None;
    if let Some(stream) = best_video(input) {
        let is_cover = stream.disposition().contains(Disposition::ATTACHED_PIC);
        let options = DecodeOptions {
            hardware: options.hardware && !is_cover,
            ..options.clone()
        };
        let info = &decoders.streams[stream.index()];
        match VideoDecoder::timed(info, &options, time) {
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
pub(super) fn open_audio(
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
pub(super) fn start_subtitles(
    showing: Option<Showing>,
    decoders: &mut Decoders,
    shared: &Arc<Shared>,
    name: &str,
) {
    if let Some(Showing { index, forced }) = showing {
        decoders.forced_alone = forced;
        let started = decoders.read_subtitles(index, shared).and_then(|read| {
            if !read {
                let mut decoder = decoders.open_subtitles(index)?;
                decoders.load_fonts(&mut decoder);
                decoders.subtitle = Some(decoder.forced_alone(forced));
            }
            Ok(())
        });
        if let Err(err) = started {
            log::warn!("{name}: skipping subtitles: {err:#}");
        }
    }
}

/// Where the media starts: the earliest start of the video and audio
/// playing, when each of them says.
pub(super) fn media_start(decoders: &Decoders) -> Option<f64> {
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
pub(super) fn media_info(
    source: &Source,
    input: &ffmpeg::format::context::Input,
    decoders: &Decoders,
    tracks: Vec<Track>,
    start_offset: Option<f64>,
) -> MediaInfo {
    let duration = (input.duration() > 0).then(|| input.duration() as f64 / AV_TIME_BASE);
    // On the playback timeline, which starts where the streams do.
    let offset = start_offset.unwrap_or(0.0);
    let chapters = chapters(input, offset).into();
    let video = decoders.video.as_ref();
    let audio = decoders.audio.as_ref();
    let sound = video
        .is_none()
        .then(|| decoders.selected(TrackKind::Audio))
        .flatten();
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
        immersive: video.map(|v| v.immersive).unwrap_or_default(),
        frame_rate: video.map(|v| 1.0 / v.frame_duration),
        video_codec: video.map(|v| v.codec_name()),
        audio_codec: audio.map(|a| a.codec_name()),
        hardware: None,
        alpha: false,
        tags: Tags::of(input, sound),
        video_track: decoders.selected(TrackKind::Video),
        audio_track: decoders.selected(TrackKind::Audio),
        subtitle_track: decoders.selected(TrackKind::Subtitle),
        forced_subtitles: decoders.forced_alone && decoders.selected(TrackKind::Subtitle).is_some(),
        tracks,
        container: ContainerDetails::of(input),
        video_details: video.map(|v| VideoDetails::of(&v.decoder)),
        audio_details: audio.map(|a| AudioDetails::of(&a.decoder)),
        chapters,
        start: offset,
    }
}

/// The file's chapters, in order, on the playback timeline, which starts
/// `offset` into the file.
pub(crate) fn chapters(input: &ffmpeg::format::context::Input, offset: f64) -> Vec<Chapter> {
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

/// Whether a read of the input should give up, as `shared` says; once it
/// `reads_on`, only as it stops: a seek is in what it's recorded in, or kept
/// in, and a read given up couldn't go on.
pub(super) fn interrupt(
    shared: &Arc<Shared>,
    reads_on: &Arc<AtomicBool>,
) -> impl Fn() -> bool + Clone + Send + Sync + 'static {
    let (shared, reads_on) = (shared.clone(), reads_on.clone());
    move || {
        if reads_on.load(Ordering::Relaxed) {
            shared.abandoned()
        } else {
            shared.interrupted()
        }
    }
}

/// A live stream's recording, as long as `options` say, to seek back in,
/// unless its server keeps what it plays, as HLS's does, or none is asked
/// for; none if it can't be made. Seeks go by the picture the decoders
/// play, else the sound. `shared` has it from then on, for parts of it to be
/// read again.
pub(super) fn recorder(
    input: &ffmpeg::format::context::Input,
    decoders: &Decoders,
    live: bool,
    options: &DecodeOptions,
    shared: &Shared,
    name: &str,
) -> Option<timeshift::Recorder> {
    let capacity = options.live_recording;
    if !live || capacity == 0 || input.format().name() == "hls" {
        return None;
    }
    let (streams, by) = keyed(input, decoders);
    let recorder = timeshift::record(streams, by, capacity)
        .inspect_err(|err| log::warn!("{name}: it won't seek, as it can't be recorded: {err}"))
        .ok()?;
    shared.is_recorded_in(recorder.recording(part::setups(input)));
    Some(recorder)
}

/// The streams of `input`, as their keyframes are noted, and the one a seek
/// goes by: the picture's that the decoders play, else the sound's.
fn keyed(
    input: &ffmpeg::format::context::Input,
    decoders: &Decoders,
) -> (Vec<timeshift::Stream>, usize) {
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
    (streams, by)
}

/// How the demux thread reads what was opened.
pub(super) enum Feeding {
    /// From its recording, while a thread of its own records the input with
    /// the recorder: a live stream.
    Recorded(ffmpeg::format::context::Input, timeshift::Recorder),
    /// In the versions it switches between: an HLS stream.
    Switched(Box<Switching>),
    /// As it was opened, and opened again to go live; or only from its start
    /// each time it's opened, where its server sends it only `whole`.
    Opened {
        input: ffmpeg::format::context::Input,
        whole: bool,
    },
}

impl Feeding {
    /// How to read what was opened to play: recorded where there's a
    /// `recorder`, and sent only `whole` or not.
    pub fn of(playing: Playing, recorder: Option<timeshift::Recorder>, whole: bool) -> Self {
        match (recorder, playing) {
            (Some(recorder), playing) => Self::Recorded(playing.into_input(), recorder),
            (None, Playing::Switching(switching)) => Self::Switched(switching),
            (None, Playing::Input(input)) => Self::Opened { input, whole },
        }
    }
}

/// Start the demux thread reading the tracks the decoders play, and the
/// subtitle tracks' packets to keep, as `feeding` says.
pub(super) fn start_demuxer(
    feeding: Feeding,
    source: &Source,
    decoders: &Decoders,
    cover: Option<&VideoDecoder>,
    serial: u64,
    shared: &Arc<Shared>,
) -> Result<Arc<Demuxer>> {
    let name = source.name();
    let queue = |kind: TrackKind| {
        decoders.selected(kind).map(|index| {
            let stream = &decoders.streams[index];
            PacketQueue::new(index, f64::from(stream.time_base)).ending_at(stream.end)
        })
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
            cover: cover.map(|c| (c.index, Cover::Awaited)),
            bytes: 0,
            ..Packets::new(serial)
        }),
        wake: Condvar::new(),
        limits: if source.is_network() {
            STREAM_READ_AHEAD
        } else {
            FILE_READ_AHEAD
        },
        shared: shared.clone(),
        publishes: true,
    });
    let name = name.to_owned();
    match feeding {
        Feeding::Recorded(input, mut recorder) => {
            let reader = {
                let shared = shared.clone();
                recorder.reader(move || shared.interrupted())
            };
            let shared = shared.clone();
            spawn_demux(reader, &demuxer, name.clone())?;
            thread::Builder::new()
                .name(::decoders::thread_name("record", &name))
                .spawn(move || {
                    guarded(&shared, &name, || {
                        timeshift::keep(input, &mut recorder, || shared.stopped(), &name);
                        Ok(())
                    });
                })
                .context("starting the recording thread")?;
        }
        Feeding::Switched(switching) => {
            spawn_demux(Versions::new(*switching), &demuxer, name)?;
        }
        Feeding::Opened { input, whole } => {
            let whole = whole.then(|| keyed(&input, decoders));
            let (source, options) = (source.clone(), &decoders.options);
            let (certificates, max_short_side) =
                (options.certificates.clone(), options.max_short_side);
            // Given up for a seek, as it was first opened.
            let (shared, reads_on) = (shared.clone(), whole.is_some());
            let reopen = {
                let shared = shared.clone();
                move || {
                    let shared = shared.clone();
                    open_input(&source, &certificates, max_short_side, move || {
                        if reads_on {
                            shared.abandoned()
                        } else {
                            shared.interrupted()
                        }
                    })
                }
            };
            if let Some(keyed) = whole {
                let whole = Whole::new(input, reopen, move || shared.interrupted(), keyed);
                spawn_demux(whole, &demuxer, name)?;
            } else {
                spawn_demux(Opened { input, reopen }, &demuxer, name)?;
            }
        }
    }
    Ok(demuxer)
}

/// Start the demux thread reading `feed` into `demuxer`'s queues.
pub(super) fn spawn_demux(
    feed: impl Feed + Send + 'static,
    demuxer: &Arc<Demuxer>,
    name: String,
) -> Result<()> {
    let demuxer = demuxer.clone();
    demuxer.shared.hooks().demux_starts(&demuxer);
    thread::Builder::new()
        .name(::decoders::thread_name("demux", &name))
        .spawn(move || {
            guarded(&demuxer.shared, &name, || {
                demux(feed, &demuxer, &name);
                Ok(())
            });
        })
        .context("starting the demux thread")?;
    Ok(())
}

#[cfg(test)]
#[path = "tests/open.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/open_samples.rs"]
mod samples;
