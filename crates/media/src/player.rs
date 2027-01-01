//! The player of one file or stream.
//!
//! A [`Player`] belongs to the UI thread. It opens a [`Source`] and decodes it
//! on threads of its own. Call [`Player::tick`] each time you draw, then draw
//! [`Player::frame`].
//!
//! A player waits for data after it opens, after a seek, and when a stream or
//! a slow disk delivers too little. [`Player::is_buffering`] reports this.
//! Playback then continues without a further call.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

use gpui::RenderImage;
use subtitles::{CueTiming, Showing};

use super::audio::Mixer;
use super::certificates::Certificates;
use super::clock::Time;
use super::contents::{Contents, File};
use super::decoder::{
    self, Around, Ask, Command, DecodeOptions, FIRST_SERIAL, MediaInfo, PartSource, Partway,
    Prefetch, Preview, Previewed, SeekMode, Shared, VideoFrame,
};
use super::filtering::SharedFilters;
use super::fitting::Speed;
use super::frame_cache::{Files, Found, FrameCache, Joined, Made};
use super::kept::KeptFrames;
use super::loudness::Measured;
use super::moving::{Go, Moving};
use super::nudge::Nudge;
use super::picking::Wanted;
#[cfg(target_os = "macos")]
use super::picture::Look;
use super::picture::{Offered, Picture, SharedTone};
#[cfg(target_os = "macos")]
use super::refreshes::Refreshes;
use super::resources::Resources;
use super::source::Source;
use super::spectrum::{BANDS, Spectrum};
use super::tempo::{MAX_SPEED, MIN_SPEED};
use super::tracks::{Track, TrackKind};
use crate::time::Seconds;
use crate::{Effects, MAX_VOLUME};
use test_hooks::Unhooked;

/// Network streams start (and resume after running dry) once this many
/// seconds have been read ahead...
const STREAM_START_SECONDS: f64 = 1.0;
/// ...and this much audio is decoded.
const STREAM_START_AUDIO_SECONDS: f64 = 0.3;
/// Start anyway after this long if there is something to play, in case the
/// read-ahead estimate is off (timestamps jumping in a live stream, say).
const STREAM_MAX_WAIT: Duration = Duration::from_secs(3);
/// The distance to the live edge, in seconds, up to which a live stream counts
/// as live. The live edge is the newest part of the stream.
pub const LIVE_NEAR: f64 = 2.0;
/// How far back the console's frame rate and lateness look.
const RECENT: Duration = Duration::from_secs(1);
/// How long a frame taken off screen between ticks is held, the GPU still
/// drawing it maybe, before it's let go of.
const GONE_FOR: Duration = Duration::from_millis(250);
/// How far ahead of the frame shown a frame step goes on to it, rather
/// than seeking: some seconds of frames decoded on, at most what a seek
/// decodes from a keyframe.
const MAX_STEP_ON: f64 = 2.0;
/// The most frames shown between ticks that are noted for the console.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const SHOWN_NOTED: usize = 600;

/// The settings to open a [`Player`] with.
#[derive(Clone)]
pub struct PlayerOptions {
    /// Whether playback starts as soon as the source is ready.
    pub autoplay: bool,
    /// Whether playback starts again at the end.
    pub looping: bool,
    /// The volume, from 0.0 to [`MAX_VOLUME`]. 1.0 is the volume of the file.
    pub volume: f32,
    /// The sound effects that are on.
    pub effects: Effects,
    /// The largest size of the shorter side of the decoded pictures, in
    /// pixels. Larger video is scaled down. `None` sets no limit.
    pub max_short_side: Option<u32>,
    /// Whether the GPU decodes the video if it can.
    pub hardware_decoding: bool,
    /// The size of the recording of a live stream, in bytes. The player can
    /// seek back within this recording. The value 0 records nothing. HLS
    /// streams are never recorded, because their servers keep a part of them.
    pub live_recording: u64,
    /// The audio and subtitle tracks to look for when the source opens.
    pub wanted: Wanted,
    /// The tone mapping of HDR video.
    pub tone: SharedTone,
    /// The filters that remove interlacing and block artifacts from the
    /// decoded frames.
    pub filters: SharedFilters,
    /// Whether the player decodes the frames around the playhead in advance
    /// while it is paused. This has no effect for streams.
    pub prefetch: bool,
    /// Whether [`Player::preview_at`] offers pictures for positions on the seek
    /// bar. This has no effect for streams.
    pub previews: bool,
    /// The clock of the player and its decoder.
    pub time: Time,
    /// The signal that the player sends when it changes, to wake the windows
    /// of the application.
    pub nudge: Nudge,
    /// The certificates of the servers of the source and of its cover art, if
    /// no certificate authority has signed them.
    pub certificates: Certificates,
    /// What the player shares with the other players of the application.
    pub resources: Resources,
}

/// What the view must do after a call of [`Player::tick`].
#[derive(Default)]
pub struct Tick {
    /// The picture that was on screen before this call, if another one
    /// replaced it.
    ///
    /// If you drew it, the GPU can still use it. Release it only after the
    /// next picture is on screen. A [`Picture::Image`] must also be removed
    /// from the texture atlas of gpui.
    pub retired: Option<Picture>,
    /// Whether the view must draw again at the next refresh of the screen,
    /// because the player changes without further calls.
    pub animate: bool,
}

/// The largest delay between picture and sound, in seconds, in both
/// directions.
pub const MAX_AUDIO_DELAY: f64 = 5.0;
/// The largest delay of subtitles, in seconds, in both directions.
pub const MAX_SUBTITLE_DELAY: f64 = 60.0;
/// A picture following sound heard elsewhere seeks there once it is this
/// far off, in seconds; nearer, its clock eases there.
const FOLLOW_SEEK: f64 = 0.5;
/// A still picture following still sound seeks there once it is this far
/// off, in seconds, about a frame: a paused clock doesn't ease.
const FOLLOW_STILL: f64 = 0.04;

/// A player of one file or stream.
///
/// Use it on the UI thread. Its methods return at once, and the decoder
/// threads do the work. When you drop the player, it stops its threads and
/// leaves its mixer.
pub struct Player {
    source: Source,
    /// What it nudges its app's windows by as it changes.
    nudge: Nudge,
    /// How it decodes, as it was opened: its resolution limit among it.
    decoding: DecodeOptions,
    /// The cache its frames are kept in: its own, till it joins its file's
    /// (`share_frames`).
    joined: Joined,
    /// Its frames in that cache.
    kept: KeptFrames,
    /// Pictures of its frames for where the pointer is along the seek
    /// bar, while they're on: a file's alone, as a stream isn't read
    /// twice.
    preview: Option<Preview>,
    /// What it knows of its media.
    contents: Contents,
    shared: Arc<Shared>,
    commands: Sender<Command>,
    mixer: Option<Arc<Mixer>>,
    /// The frame on screen, shared with what draws its frames off the main
    /// thread, where there's that (`feed`).
    on_screen: os::Screen,
    /// Draws its frames off the main thread, as each comes due.
    #[cfg(target_os = "macos")]
    feed: Arc<os::PlayerFeed>,
    /// Whether the user wants playback to run, and whether it has since.
    run: Run,
    /// Whether it waits for data, has it, or played out.
    phase: Phase,
    /// The last seek, scrub or step on, and the step and skips pressed
    /// while one was on its way (`step_to`, `seek_by`).
    moving: Moving,
    network: bool,
    /// Where a live stream plays against its live edge.
    live: Live,
    looping: bool,
    muted: bool,
    volume: f32,
    effects: Effects,
    measured: Option<Measured>,
    /// How fast it plays: 1 at its own speed.
    speed: f64,
    /// What the subtitles' times are multiplied by to show.
    subtitle_speed: Speed,
    stats: Stats,
    recent: Recent,
}

/// Whether a player waits for data, has it, or played out.
#[derive(Clone, Copy)]
enum Phase {
    /// Waiting for data after opening, seeking or a network stall, since
    /// `since`; the clock is held.
    Waiting {
        since: Instant,
        /// It had played out, as a live stream can before it's sent live:
        /// it's played out still once it has what it waits for.
        ended: bool,
        /// It ran dry as it played (`Player::ran_dry`).
        dry: bool,
    },
    /// It has what it plays from.
    Ready,
    /// It played through to its end and stopped there, not looping.
    Ended,
}

impl Phase {
    fn is_waiting(self) -> bool {
        matches!(self, Phase::Waiting { .. })
    }

    /// It played out, whether or not it waits for data since.
    fn has_ended(self) -> bool {
        matches!(self, Phase::Ended | Phase::Waiting { ended: true, .. })
    }
}

/// Whether the user wants a player's playback to run.
#[derive(Clone, Copy, PartialEq)]
enum Run {
    Paused,
    Playing {
        /// It has moved since it was set to: what it plays from was there.
        /// A seek or a stall after doesn't take it back.
        started: bool,
    },
}

/// Where a live stream plays against its live edge.
#[derive(Clone, Copy)]
enum Live {
    /// At its live edge, as it plays until it's seeked back.
    AtEdge {
        /// Where it last played there, and when: the edge moves on with the
        /// time.
        edge: Option<(f64, Instant)>,
        /// Paused there once it had played: played again, it goes on from
        /// where the stream is now.
        paused: bool,
    },
    /// Seeked back from its live edge, or opened behind it.
    Behind {
        /// Where the edge was then, and when: the edge moves on with the
        /// time.
        edge: (f64, Instant),
    },
}

impl Live {
    /// Where the live edge was last known to be, and when.
    fn edge(self) -> Option<(f64, Instant)> {
        match self {
            Live::AtEdge { edge, .. } => edge,
            Live::Behind { edge } => Some(edge),
        }
    }
}

/// Statistics of the playback, for diagnostics.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlaybackStats {
    /// The number of frames that were shown in the last second.
    pub shown_fps: f64,
    /// The number of frames that were shown since the source opened.
    pub shown: u64,
    /// The number of frames that were decoded but never shown since the source
    /// opened.
    pub dropped: u64,
    /// The average delay of the frames of the last second against the clock,
    /// in seconds. Frames that were early lower it. `None` means that no frame
    /// was shown in that time.
    pub lateness: Option<f64>,
    /// The number of decoded frames that wait to be shown.
    pub queued_frames: usize,
    /// The length of the decoded sound that waits to be heard, in seconds.
    pub queued_audio: f64,
    /// The length of the media that was read ahead of the playhead, in
    /// seconds. It is infinite when the source was read to its end.
    pub read_ahead: f64,
}

/// The frames shown in the last `RECENT`, and how late each was.
#[derive(Default)]
struct Recent {
    shown: VecDeque<(Instant, f64)>,
    total: u64,
    dropped: u64,
}

impl Recent {
    /// Note a frame shown `at`, `lateness` late, `dropped` passed over.
    fn record(&mut self, at: Instant, lateness: f64, dropped: u32) {
        while self
            .shown
            .front()
            .is_some_and(|(shown, _)| at.saturating_duration_since(*shown) > RECENT)
        {
            self.shown.pop_front();
        }
        self.shown.push_back((at, lateness));
        self.total += 1;
        self.dropped += u64::from(dropped);
    }

    /// Frames a second and their mean lateness, over the `RECENT` till
    /// `now`.
    fn rate(&self, now: Instant) -> (f64, Option<f64>) {
        let lately: Vec<f64> = self
            .shown
            .iter()
            .filter(|(at, _)| now.saturating_duration_since(*at) <= RECENT)
            .map(|(_, lateness)| *lateness)
            .collect();
        let count = lately.len() as f64;
        let lateness = (!lately.is_empty()).then(|| lately.iter().sum::<f64>() / count);
        (count / RECENT.as_secs_f64(), lateness)
    }
}

/// Debug-level playback statistics, logged every few seconds while playing.
struct Stats {
    name: String,
    since: Instant,
    shown: u32,
    dropped: u32,
    /// Sum of (clock - pts) for shown frames, to spot A/V drift.
    lateness: f64,
}

impl Stats {
    /// Note a frame shown `at`.
    fn record(&mut self, at: Instant, lateness: f64, dropped: u32) {
        self.shown += 1;
        self.dropped += dropped;
        self.lateness += lateness;
        let elapsed = at.saturating_duration_since(self.since).as_secs_f64();
        if elapsed >= 5.0 {
            log::debug!(
                "{}: {:.1} fps shown, {} dropped, video {:+.1} ms vs clock",
                self.name,
                self.shown as f64 / elapsed,
                self.dropped,
                self.lateness / self.shown as f64 * 1000.0
            );
            *self = Stats::new(std::mem::take(&mut self.name), at);
        }
    }

    /// Counting from `since`.
    fn new(name: String, since: Instant) -> Self {
        Self {
            name,
            since,
            shown: 0,
            dropped: 0,
            lateness: 0.0,
        }
    }
}

impl Player {
    /// Opens `source` and starts to decode it in the background.
    ///
    /// The call returns at once. [`info`](Self::info) returns the contents
    /// when they are known, and [`error`](Self::error) returns the reason if
    /// the source cannot play.
    ///
    /// The sound goes to `mixer`. With `None`, the player decodes no sound.
    pub fn open(source: Source, mixer: Option<Arc<Mixer>>, mut options: PlayerOptions) -> Self {
        let wanted = std::mem::take(&mut options.wanted);
        let measured = wanted.measured;
        let (mut player, commands) = Self::new(source, mixer, options);
        player.measured = measured;
        // Its first frames are kept, paused.
        player.keep_frames();
        decoder::spawn(
            player.source.clone(),
            player.shared.clone(),
            player.decoding.clone(),
            wanted,
            commands,
            player.joined.clone(),
        );
        // Opening, it changes by itself till it shows its first frame.
        player.nudge();
        player
    }

    /// Creates a player that failed for the reason `why`, and that never reads
    /// `source`.
    ///
    /// Use this for a source that is not safe to open. To play the source, open
    /// it in a new player.
    pub fn unopened(
        source: Source,
        mixer: Option<Arc<Mixer>>,
        options: PlayerOptions,
        why: String,
    ) -> Self {
        // The previews and the frames kept in advance read the source too.
        let options = PlayerOptions {
            previews: false,
            prefetch: false,
            ..options
        };
        let (mut player, _) = Self::new(source, mixer, options);
        player.fail(why);
        player
    }

    /// A player with nothing that decodes for it yet, and the commands for
    /// what will.
    fn new(
        source: Source,
        mixer: Option<Arc<Mixer>>,
        options: PlayerOptions,
    ) -> (Self, mpsc::Receiver<Command>) {
        let volume = options.volume.clamp(0.0, MAX_VOLUME);
        let (reports, heard) = mpsc::channel();
        let joined = Joined::alone();
        let shared = Arc::new(
            Shared::on(
                mixer.as_ref().map(|mixer| mixer.sample_rate()),
                volume,
                options.time.clone(),
            )
            .nudging(options.nudge.clone())
            .reporting(reports),
        );
        let contents = Contents::new(heard, shared.audio().cloned());
        let opened = options.time.now();
        if let (Some(mixer), Some(audio)) = (&mixer, shared.audio()) {
            audio.set_effects(options.effects);
            mixer.add_source(audio.clone());
        }
        let name = source.name();
        let network = source.is_network();
        let (commands, receiver) = mpsc::channel();
        let decoding = DecodeOptions {
            max_short_side: options.max_short_side,
            hardware: options.hardware_decoding,
            live_recording: options.live_recording,
            certificates: options.certificates.clone(),
            decoders: options.resources.decoders.clone(),
            tone: options.tone.clone(),
            filters: options.filters.clone(),
            fonts: options.resources.fonts.clone(),
        };
        let preview = (options.previews && !network).then(|| {
            Preview::new(
                source.clone(),
                decoding.clone(),
                options.time.clone(),
                previews_from(&joined.cache),
                options.nudge.clone(),
            )
        });
        let on_screen = os::Screen::default();
        #[cfg(target_os = "macos")]
        let feed = Arc::new(os::PlayerFeed::new(shared.clone(), on_screen.clone()));
        let player = Self {
            source,
            nudge: options.nudge.clone(),
            decoding,
            joined,
            kept: KeptFrames::new(options.prefetch && !network),
            preview,
            stats: Stats::new(name, opened),
            recent: Recent::default(),
            network,
            contents,
            shared,
            commands,
            mixer,
            #[cfg(target_os = "macos")]
            feed,
            on_screen,
            run: if options.autoplay {
                Run::Playing { started: false }
            } else {
                Run::Paused
            },
            phase: Phase::Waiting {
                since: opened,
                ended: false,
                dry: false,
            },
            moving: Moving::default(),
            live: Live::AtEdge {
                edge: None,
                paused: false,
            },
            looping: options.looping,
            muted: false,
            volume,
            effects: options.effects,
            measured: options.wanted.measured,
            speed: 1.0,
            subtitle_speed: Speed::AsTimed,
        };
        (player, receiver)
    }

    /// Takes in what the decoder threads found out about the source since the
    /// last call, and what the thread for previews did. Returns `true` if there
    /// was something.
    ///
    /// [`tick`](Self::tick) does this too, but does not say whether there was
    /// something. The decoder threads send a [`Nudge`] each time.
    pub fn hear(&mut self) -> bool {
        let previewed = self.preview.as_mut().is_some_and(Preview::hear);
        let heard = self.contents.hear(self.shared.clock().now());
        if self.contents.take_kept_gone() {
            self.kept.forget_told();
        }
        heard || previewed
    }

    /// Returns `true` if [`share_frames`](Self::share_frames) has something to
    /// do.
    pub fn has_frames_to_share(&self) -> bool {
        match self.contents.file() {
            File::Unread => false,
            File::Read(_) => true,
            File::Joined => self.kept.is_unbalanced(),
        }
    }

    /// Shares the decoded frames with the other players of the file, and
    /// divides the memory for frames between all players of `files` again.
    /// Returns the pictures of the frames that were removed.
    ///
    /// Until the first call, the player keeps its frames in a cache of its own.
    /// It joins the cache of its file in the first call after its decode thread
    /// has read which file it is. Call this after each [`hear`](Self::hear) and
    /// [`tick`](Self::tick), with the same `files` for all players.
    #[must_use = "letting go of pictures takes a while: choose where"]
    pub fn share_frames(&mut self, files: &mut Files) -> Vec<Picture> {
        if !self.has_frames_to_share() {
            return Vec::new();
        }
        if let Some(file) = self.contents.join_file() {
            self.join(file, files);
        }
        self.kept.balanced();
        files.balance()
    }

    /// Join the cache of the file that `file` tells apart, if its players share
    /// one.
    fn join(&mut self, file: Option<String>, files: &mut Files) {
        let Some(before) = files.join(&mut self.joined, file) else {
            return;
        };
        self.kept.joined();
        if let Some(preview) = &mut self.preview {
            preview.look_in(&self.joined.cache);
        }
        // Taken there before the decode thread moves those kept till now.
        self.keep_frames();
        let place = self.joined.clone();
        self.send(Command::Join { place, before });
    }

    /// Look which subtitles show now.
    fn show_cues(&mut self) {
        self.contents.show(self.shared.clock().now());
    }

    /// Returns what the source contains, or `None` if it is not known yet.
    pub fn info(&self) -> Option<Arc<MediaInfo>> {
        self.contents.info().cloned()
    }

    /// Returns `true` if the contents of the source are known, and the player
    /// is at its start position.
    ///
    /// A stream can ask to start at a later position. The next
    /// [`tick`](Self::tick) moves the player there.
    pub fn is_known(&self) -> bool {
        self.contents.is_known()
    }

    /// Returns `true` if the player has chosen the subtitles that it starts
    /// with.
    ///
    /// This happens after the contents are known, when the subtitle files next
    /// to the source were found.
    pub fn subtitles_settled(&self) -> bool {
        self.contents.subtitles_settled()
    }

    /// Returns `true` if there are pictures for positions on the seek bar.
    ///
    /// Returns `false` for a stream, for a file without video, while previews
    /// are off, and while the contents are not known.
    pub fn has_previews(&self) -> bool {
        self.preview.is_some() && self.ask_at(0.0).is_some()
    }

    /// Requests the picture of the video track that plays at the media time
    /// `time`, in seconds, and returns what is available now.
    ///
    /// The request replaces the one before. Call this again with the same time
    /// until the result is [`Previewed::Exact`] or [`Previewed::Nothing`]. If
    /// there are no [previews](Self::has_previews), the result is
    /// [`Previewed::Nothing`].
    pub fn preview_at(&mut self, time: f64) -> Previewed {
        match (self.ask_at(time), &mut self.preview) {
            (Some(ask), Some(preview)) => preview.at(ask),
            _ => Previewed::Nothing,
        }
    }

    /// What its previews are asked for the frame at `time`: none while it
    /// isn't known to have video.
    fn ask_at(&self, time: f64) -> Option<Ask> {
        let info = self.info().filter(|info| info.has_video)?;
        Some(Ask {
            time,
            stream: info.selected(TrackKind::Video)?,
            pick: self.contents.pick_number(TrackKind::Video),
            colors: self.decoding.tone.colors(),
            start: self.shared.start_offset()?,
            end: self.duration(),
        })
    }

    /// Returns `true` if the source has video. Returns `false` while the
    /// contents are not known.
    pub fn has_video(&self) -> bool {
        self.contents.info().is_some_and(|i| i.has_video)
    }

    /// Returns `true` if the source has sound. Returns `false` while the
    /// contents are not known.
    pub fn has_audio(&self) -> bool {
        self.contents.info().is_some_and(|i| i.has_audio)
    }

    /// Returns the time until the next decoded frame is due.
    ///
    /// Returns `None` while the player is paused or waits for data, or if no
    /// frame is ready. Use this to choose the time of the next
    /// [`tick`](Self::tick) without a window.
    pub fn until_next_frame(&self) -> Option<Duration> {
        if !self.is_set_to_play() || self.phase.is_waiting() {
            return None;
        }
        let next = self.shared.next_frame_time()?;
        Some(wait_for(next - self.shared.clock().now()))
    }

    /// Returns the reason that the source cannot play, or `None` if there was
    /// no error. The text is for the user.
    pub fn error(&self) -> Option<String> {
        self.shared.error()
    }

    /// Marks the player as failed for the reason `why`. The player then shows
    /// nothing more. An earlier error stays.
    pub fn fail(&mut self, why: String) {
        self.shared.fail(why);
    }

    /// Returns the kind of the pictures that were converted last, and which
    /// tone mapping curves they have. Before the first picture, this is
    /// [`Offered::Sdr`].
    pub fn offered(&self) -> Offered {
        self.contents.offered()
    }

    /// Returns the picture on screen, or `None` before the first one.
    pub fn frame(&self) -> Option<Picture> {
        self.on_screen
            .read()
            .current
            .as_ref()
            .map(|f| f.picture.clone())
    }

    /// Returns the time of the frame on screen in the media, in seconds.
    pub fn frame_pts(&self) -> Option<f64> {
        self.on_screen.read().current.as_ref().map(|f| f.pts)
    }

    /// Returns the time of the frame on screen in the time base of its stream.
    /// Pass it to [`still::grab`](crate::still::grab) to decode the frame
    /// again.
    pub fn frame_timestamp(&self) -> Option<i64> {
        self.on_screen
            .read()
            .current
            .as_ref()
            .and_then(|f| f.timestamp)
    }

    /// Returns `true` if the picture on screen is made of the second field of
    /// its frame, which deinterlacing shows halfway to the next frame.
    pub fn shows_second_field(&self) -> bool {
        (self.on_screen.read().current.as_ref()).is_some_and(|f| f.second_field)
    }

    /// Returns the object that draws the frames of this player outside the
    /// main thread, each when it is due.
    #[cfg(target_os = "macos")]
    pub fn feed(&self) -> Arc<os::PlayerFeed> {
        self.feed.clone()
    }

    /// Returns the source that plays.
    pub fn source(&self) -> &Source {
        &self.source
    }

    /// Returns the certificates that the player was opened with. See
    /// [`PlayerOptions::certificates`].
    pub fn certificates(&self) -> &Certificates {
        &self.decoding.certificates
    }

    /// Returns the resolution limit that the player was opened with. See
    /// [`PlayerOptions::max_short_side`].
    pub fn max_short_side(&self) -> Option<u32> {
        self.decoding.max_short_side
    }

    /// Returns the cover art, or `None` if there is none or it was not found
    /// yet.
    pub fn cover(&self) -> Option<Arc<RenderImage>> {
        self.contents.cover().map(|cover| cover.image.clone())
    }

    /// Returns the cover art as a JPEG or PNG file, for a speaker or a cast
    /// device to show.
    ///
    /// This is the file from the media if it is a JPEG or PNG of at most 512
    /// KiB. Otherwise it is a JPEG with sides of at most 600 pixels.
    pub fn speaker_cover(&self) -> Option<Arc<[u8]>> {
        self.contents.cover()?.for_speakers.clone()
    }

    /// Downloads the picture at `url` in the background, and shows it as the
    /// cover. The player ignores it if the file has cover art of its own, or a
    /// cover file next to it.
    pub fn show_sent_cover(&mut self, url: String) {
        self.contents.expect_sent_cover();
        decoder::cover_file::show_sent(url, &self.shared, self.decoding.clone());
    }

    /// Returns `true` if the player has finished its search for cover art.
    /// Before that, a cover can still appear. The search starts after
    /// [`info`](Self::info) is known, so the information is always there when
    /// this is `true`.
    pub fn cover_known(&self) -> bool {
        self.contents.cover_known()
    }

    /// Returns `true` if the player is set to play and has not failed. It can
    /// wait for data at the same time.
    pub fn is_playing(&self) -> bool {
        self.is_set_to_play() && !self.shared.has_failed()
    }

    /// Returns `true` if the player failed while it was set to play.
    pub fn failed_playing(&self) -> bool {
        self.is_set_to_play() && self.shared.has_failed()
    }

    /// Returns `true` if playback waits for data, after the player opened,
    /// after a seek, or because too little data came.
    pub fn is_buffering(&self) -> bool {
        self.phase.is_waiting() && self.error().is_none()
    }

    /// Returns `true` if the player waits for data and the user can notice it.
    ///
    /// This applies to streams, and to files on a disk that is too slow. A
    /// file normally has its data at once when it opens or seeks, so that is
    /// not reported here.
    pub fn is_stalled(&self) -> bool {
        self.is_buffering()
            && (self.network || matches!(self.phase, Phase::Waiting { dry: true, .. }))
    }

    /// Returns `true` if a seek is not complete, and the screen still shows
    /// the frame from before it.
    pub fn is_seeking(&self) -> bool {
        self.is_buffering()
            && (self.on_screen.read().current.as_ref())
                .is_some_and(|f| f.serial != self.shared.serial())
    }

    /// Returns `true` if the source is a network stream.
    pub fn is_network(&self) -> bool {
        self.network
    }

    /// Returns `true` for a live network stream. Such a stream has no
    /// duration.
    pub fn is_live(&self) -> bool {
        self.contents.info().is_some_and(|i| i.live)
    }

    /// Returns `true` if the source is a live stream that can seek back. The
    /// server keeps a part of the stream, or the player records it.
    pub fn seeks_back(&self) -> bool {
        self.contents.info().is_some_and(|i| i.seeks_back)
    }

    /// Returns where a part of the stream that plays can be read again, to save
    /// it.
    ///
    /// For a live stream, this is the recording, or the part that its server
    /// keeps. Any other stream is opened a second time. Returns `None` for a
    /// file, before the contents are known, and for a live stream that nobody
    /// keeps.
    pub fn part_source(&self) -> Option<PartSource> {
        let info = self.contents.info()?;
        if !self.source.is_network() || (info.live && !info.seeks_back) {
            return None;
        }
        let start = if info.live {
            self.shared.start_offset()?
        } else {
            info.start
        };
        Some(match self.shared.recording() {
            Some(recording) => PartSource::recorded(recording.clone(), info, start),
            None => {
                let certificates = self.decoding.certificates.clone();
                PartSource::streamed(self.source.clone(), certificates, info, start)
            }
        })
    }

    /// Returns the distance between the playhead and the live edge, in
    /// seconds. Returns `None` if the source is not live.
    ///
    /// The distance grows while the player is paused or waits for data.
    pub fn behind_live(&self) -> Option<f64> {
        if !self.is_live() {
            return None;
        }
        let behind = self.live.edge().map_or(0.0, |(edge, at)| {
            let now = self.shared.time().now();
            edge + now.saturating_duration_since(at).as_secs_f64() - self.position()
        });
        Some(behind.max(0.0))
    }

    /// Moves a live stream to its live edge. This does nothing if it already
    /// plays there, or if the source is not live.
    pub fn go_live(&mut self) {
        if self
            .behind_live()
            .is_some_and(|behind| behind > LIVE_NEAR || matches!(self.live, Live::Behind { .. }))
        {
            self.catch_up_live();
        }
    }

    /// Returns `true` if playback starts again at the end.
    pub fn is_looping(&self) -> bool {
        self.looping
    }

    /// Returns `true` if the sound is muted.
    pub fn is_muted(&self) -> bool {
        self.muted
    }

    /// Returns the mixer that gets the sound. Use it to open another source in
    /// the place of this one.
    pub fn mixer(&self) -> Option<Arc<Mixer>> {
        self.mixer.clone()
    }

    /// Moves the sound to another mixer, together with the sound that is
    /// already decoded. Use it when the player must play through another
    /// output.
    pub fn set_mixer(&mut self, mixer: Option<Arc<Mixer>>) {
        let same = match (&self.mixer, &mixer) {
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            (old, new) => old.is_none() && new.is_none(),
        };
        if same {
            return;
        }
        if let Some(audio) = self.shared.audio() {
            let then = (self.mixer.as_ref()).and_then(|old| old.remove_source(audio));
            if let Some(new) = &mixer {
                new.add_source(audio.clone());
                new.run_into(audio, then);
            }
        }
        self.mixer = mixer;
    }

    /// Returns the volume, from 0.0 to [`MAX_VOLUME`].
    pub fn volume(&self) -> f32 {
        self.volume
    }

    /// Returns the duration in seconds. Returns `None` if it is not known, and
    /// for a live stream.
    pub fn duration(&self) -> Option<f64> {
        self.contents.info().and_then(|i| i.duration)
    }

    /// Returns the position of the playhead in seconds.
    ///
    /// It is never after the end of the media. For a live stream, 0 is the
    /// position where the stream opened, so an earlier position is negative.
    pub fn position(&self) -> f64 {
        self.within(self.shared.clock().now())
    }

    /// `time`, no further than the start or the end.
    fn within(&self, time: f64) -> f64 {
        match self.duration() {
            Some(duration) => time.clamp(0.0, duration),
            // A live stream may be seeked back to before it was opened.
            None if self.is_live() => time,
            None => time.max(0.0),
        }
    }

    /// Returns the current peak level of the sound. The value 0.0 is silence,
    /// and 1.0 is full scale.
    pub fn level(&self) -> f32 {
        self.shared.audio().map_or(0.0, |a| a.peak())
    }

    /// Returns the loudness of each frequency band of the sound that is heard
    /// now, from 0.0 to 1.0.
    ///
    /// The first band has the lowest frequencies. All bands are 0.0 while the
    /// player is silent. Keep `spectrum` between calls, so that its buffers
    /// are used again.
    pub fn bands(&self, spectrum: &mut Spectrum) -> [f32; BANDS] {
        let playing = self.shared.audio().filter(|audio| audio.peak() > 0.0);
        playing.map_or([0.0; BANDS], |audio| {
            spectrum.bands(audio.heard(), audio.sample_rate(), audio.gain())
        })
    }

    /// Returns `true` if playback reached the end and stopped there.
    ///
    /// [`play`](Self::play) then starts again from the beginning. A seek to
    /// any position clears this state.
    pub fn has_played_out(&self) -> bool {
        self.phase.has_ended()
    }

    /// Starts or resumes playback.
    ///
    /// After the end, playback starts again from the beginning. A live stream
    /// that was paused at its live edge continues at the current live edge.
    pub fn play(&mut self) {
        self.nudge();
        self.moving.play();
        self.on_screen.write().moves.end_step();
        if self.phase.has_ended() {
            self.seek(Seconds(0.0));
        } else if matches!(self.live, Live::AtEdge { paused: true, .. }) {
            self.catch_up_live();
        } else {
            // Its decoder wakes, if it rests, to play on after the frames
            // queued, which play meanwhile.
            self.send(Command::Wake);
        }
        if self.run == Run::Paused {
            self.run = Run::Playing { started: false };
        }
        self.apply_running();
        self.note_started();
        self.keep_frames();
    }

    /// Pauses playback.
    pub fn pause(&mut self) {
        let playing_live = self.has_started() && self.is_live();
        if let Live::AtEdge { paused, .. } = &mut self.live {
            *paused |= playing_live;
        }
        self.run = Run::Paused;
        self.apply_running();
        self.note_started();
        self.keep_frames();
    }

    /// Prepares the decoder to continue from the current frame.
    ///
    /// The decoder of a paused player can rest to free memory. Call this when
    /// the user is about to act, for example when the pointer reaches the
    /// controls. The decoder then stays ready for a while.
    pub fn warm(&mut self) {
        // Played out, play seeks back to the start, waking it then.
        if !self.phase.has_ended() {
            self.send(Command::Wake);
        }
    }

    /// Sets whether the decoder must never rest, for example while the media
    /// is cast to a device. With `false`, it can rest again after a while in
    /// pause.
    pub fn stay_awake(&self, awake: bool) {
        self.send(Command::StayAwake(awake));
    }

    /// Returns `true` if the player is set to play and has already moved since
    /// then. It is `false` while the first data is still missing.
    pub fn has_started(&self) -> bool {
        self.run == (Run::Playing { started: true })
    }

    /// Whether the user wants playback to run, whether or not it has
    /// failed or waits for data.
    fn is_set_to_play(&self) -> bool {
        matches!(self.run, Run::Playing { .. })
    }

    /// Note whether it has started, as it's set to play or not, and as it
    /// waits for data or not.
    fn note_started(&mut self) {
        let waiting = self.phase.is_waiting();
        if let Run::Playing { started } = &mut self.run {
            *started |= !waiting;
        }
    }

    /// Moves to the position `time`.
    ///
    /// In a file, the player moves to the exact position. A live stream can
    /// start at a keyframe near it, and moves only if
    /// [`seeks_back`](Self::seeks_back) is `true`. A position at or after its
    /// live edge has the same effect as [`go_live`](Self::go_live).
    ///
    /// A position outside the media moves to its start or its end.
    pub fn seek(&mut self, time: Seconds) {
        self.seek_to(time.0, SeekMode::Exact);
    }

    /// Moves to the exact position `time` as a frame step.
    ///
    /// If the player is paused and `time` is at most two seconds ahead, the
    /// player decodes on to it without a seek. Otherwise it seeks. If a seek
    /// or a step is not complete, the new step waits until the frame of that
    /// one shows. A new seek cancels a step that waits.
    pub fn step_to(&mut self, Seconds(time): Seconds) {
        self.nudge();
        // Skips waiting are where it steps from (`seeking_to`).
        let steps_on = self.steps_on(time);
        let go = self.moving.step(time, self.is_seeking(), steps_on);
        self.go(go);
    }

    /// Whether it can step on to `time` without a seek: as a paused player
    /// that has what it plays from, where it's ahead of the frame shown by
    /// no more than `MAX_STEP_ON`. Not from a scrub's (`Moving::step`).
    fn steps_on(&self, time: f64) -> bool {
        let ahead = (self.on_screen.read().current.as_ref())
            .filter(|f| f.serial == self.shared.serial())
            .is_some_and(|f| time > f.pts && time - f.pts <= MAX_STEP_ON);
        ahead && !self.is_set_to_play() && !self.is_live() && matches!(self.phase, Phase::Ready)
    }

    /// Step on to `time` without a seek (`steps_on`). The clock is set to
    /// it, and the frames queued or decoded on to it are passed over to the
    /// last by then, the one a seek to it shows (`take_step`); the sound
    /// before it too, queued or decoded on to.
    fn step_on(&mut self, time: f64) {
        // A decoder resting wakes to decode on after the frames queued,
        // stepped on to meanwhile.
        self.send(Command::Wake);
        self.shared.clock().set(time);
        if let Some(audio) = self.shared.audio() {
            audio.pass_over(time);
        }
        self.on_screen.write().moves = Moves::Stepped;
        // The sound passed over makes room to decode more.
        self.shared.ring();
    }

    /// Do what a move asks (`Moving`), which has already noted it.
    fn go(&mut self, go: Go) {
        match go {
            Go::Stay => {}
            Go::StepOn(to) => self.step_on(to),
            Go::Seek(to) => self.go_to(to, SeekMode::Exact),
            Go::Skip(by) => {
                let forward = by > 0.0;
                self.go_to(self.position() + by, SeekMode::Skip { forward });
            }
        }
    }

    /// Whether the frame a step on to `time` goes to is on screen: the
    /// next queued is past it, or none is coming, as the picture had
    /// `ended` before the frames due were taken. Its end read later, the
    /// last frame may be queued still, its decoder having said it ended
    /// since.
    fn stepped_to(&self, time: f64, ended: bool) -> bool {
        (self.shared.next_frame_time()).is_some_and(|pts| pts > time) || ended
    }

    /// Returns the position that a seek, a step or a skip is on its way to, in
    /// seconds. Returns `None` if nothing is on its way.
    pub fn seeking_to(&self) -> Option<f64> {
        (self.moving).seeking_to(self.is_seeking(), self.position(), |to| self.within(to))
    }

    /// Shows the frame at `time` without sound, while the user drags the
    /// slider of the seek bar.
    ///
    /// A frame that is far from a keyframe takes a while to decode. The player
    /// can then show the keyframe first. If you call this again before the
    /// frame shows, the player finishes the first call and then goes to the
    /// newest position.
    ///
    /// Call [`seek`](Self::seek) at the end of the drag, to continue from
    /// there. Live streams ignore this call.
    pub fn scrub(&mut self, time: Seconds) {
        self.seek_to(time.0, SeekMode::Scrub);
    }

    fn seek_to(&mut self, time: f64, mode: SeekMode) {
        self.moving.let_go();
        self.go_to(time, mode);
    }

    /// Seek to `time` as `mode` says, with what moves it noted already.
    fn go_to(&mut self, time: f64, mode: SeekMode) {
        self.on_screen.write().moves.end_step();
        let (time, mode) = if self.is_live() {
            if !self.seeks_back() || mode == SeekMode::Scrub {
                return;
            }
            // As far as the live edge, it's live; short of it, the seek
            // says where it landed, the server keeping only so much.
            let edge = self.position() + self.behind_live().unwrap_or(0.0);
            if time >= edge {
                self.go_live();
                return;
            }
            if matches!(self.live, Live::AtEdge { .. }) {
                self.live = Live::Behind {
                    edge: (edge, self.shared.time().now()),
                };
            }
            let forward = time > self.position();
            (time, SeekMode::Skip { forward })
        } else {
            let time = match self.duration() {
                Some(duration) => time.clamp(0.0, duration),
                None => time.max(0.0),
            };
            (time, mode)
        };
        let serial = self.shared.new_serial();
        // A frame kept shows at once, the decoder going on exactly from it;
        // a scrub's leaves it be, as the drag's end seeks. Else
        // prefetching gives way to the seek.
        let kept = self.find_kept(time, mode, serial);
        let (time, mode) = match &kept {
            Some(_) if mode == SeekMode::Scrub => (time, mode),
            Some((to, _)) => (*to, SeekMode::Exact),
            None => {
                self.kept.stop_filling();
                (time, mode)
            }
        };
        self.phase = Phase::Ready;
        // A scrub waits for nothing: it has no sound, and plays on only
        // after a seek.
        let scrub = mode == SeekMode::Scrub;
        self.moving.sought(scrub);
        self.on_screen.write().scrubbing = scrub;
        if scrub {
            self.apply_running();
        } else {
            self.start_buffering(false);
        }
        // Those decoded till now, of the time before it, too.
        self.hear();
        let from = self.shared.clock().now();
        self.contents.seeked(from, time);
        self.shared.clock().set(time);
        self.show_cues();
        let sent = match kept {
            Some((_, found)) => {
                let now = self.shared.time().now();
                self.on_screen.write().show(found.shown(serial), now);
                mode != SeekMode::Scrub
            }
            None => true,
        };
        if sent {
            self.send(Command::Seek { time, serial, mode });
        }
    }

    /// Where the seek numbered `serial` to `time` lands and the frame it
    /// shows there, if that frame is kept: an exact seek's or a scrub's, at
    /// `time`; a skip's where the demuxer lands it, else at `time` if that
    /// one is. Those made otherwise let go of first.
    fn find_kept(&mut self, time: f64, mode: SeekMode, serial: u64) -> Option<(f64, Found)> {
        self.keep_frames();
        if !self.keeps_frames() {
            return None;
        }
        KeptFrames::find(&self.joined, self.made(), (time, mode), serial)
    }

    /// How its frames are made now: of the latest pick of a video track,
    /// converted as its block has them.
    fn made(&self) -> Made {
        Made {
            pick: self.contents.pick_number(TrackKind::Video),
            look: self.decoding.tone.look(),
        }
    }

    /// Whether it keeps the frames it decodes now: paused, or playing
    /// beside another player of the file, for that one to show too; its
    /// video shown as decoded, not filtered, and not live, as far as it's
    /// known.
    fn keeps_frames(&self) -> bool {
        (!self.is_set_to_play() || self.joined.cache.shared())
            && !self.decoding.filters.get().any()
            && (self.info()).is_none_or(|info| info.has_video && !info.live)
    }

    /// Keep the frames it decodes, made as they are now, if it does now,
    /// telling the cache how it plays; else let go of those kept.
    fn keep_frames(&mut self) {
        let takes = self.keeps_frames().then(|| self.made());
        let playing = self.is_set_to_play().then_some(self.speed);
        let from = (self.position(), self.shared.serial());
        self.kept.keep(&self.joined, takes, playing, from);
    }

    /// What to fill the cache around: the playhead, while it keeps frames
    /// paused and nothing's on its way, a seek it waits on, a step or a
    /// scrub.
    /// The seek a frame kept was shown for isn't waited on: what's around
    /// it is wanted more.
    fn around(&self) -> Option<Around> {
        if !self.kept.prefetches()
            || self.is_set_to_play()
            || !self.keeps_frames()
            || !self.moving.is_still()
            || self.is_seeking()
        {
            return None;
        }
        let info = self.info()?;
        Some(Around {
            time: self.position(),
            taker: self.joined.taker,
            seek: self.shared.serial(),
            stream: info.selected(TrackKind::Video)?,
            made: self.made(),
            start: self.shared.start_offset()?,
            end: self.duration(),
        })
    }

    /// Go on from where a live stream is now, letting go of what was read
    /// of it before: it's opened again, and its clock set to where that
    /// lands.
    fn catch_up_live(&mut self) {
        self.moving.caught_up();
        self.live = Live::AtEdge {
            edge: None,
            paused: false,
        };
        let serial = self.shared.new_serial();
        self.start_buffering(false);
        self.hear();
        self.contents.clear_cues();
        self.show_cues();
        let time = self.position();
        self.send(Command::Seek {
            time,
            serial,
            mode: SeekMode::Live,
        });
    }

    /// Decodes the frame on screen again, for example after a change of the
    /// gamma.
    ///
    /// Use this for a paused player. The old picture stays on screen until the
    /// new one is ready. If a seek is on its way, the player repeats that
    /// seek. This does nothing for a live stream.
    pub fn refresh(&mut self) {
        // A live stream's picture comes again soon enough, and it'd leave
        // the live edge.
        if self.is_live() {
            return;
        }
        // Those kept were converted as before.
        self.kept.close(&self.joined);
        if let Some(time) = self.seeking_to() {
            self.seek(Seconds(time));
            return;
        }
        let shown = (self.on_screen.read().current.as_ref()).map(|f| (f.pts, f.timestamp));
        let Some((time, timestamp)) = shown else {
            return;
        };
        // By its timestamp: a seek to its time shows the frame before it,
        // where that one seems to end a little later than this one starts.
        let mode = timestamp.map_or(SeekMode::Exact, |timestamp| SeekMode::Frame { timestamp });
        self.seek_to(time, mode);
    }

    /// Selects the track to play for this kind. `None` hides the subtitles.
    ///
    /// A new video or audio track starts at the playhead, and the picture
    /// stays on screen until then. In a live stream, it starts with the next
    /// data. If the track cannot play, the player goes back to the track
    /// before it.
    pub fn select_track(&mut self, kind: TrackKind, index: Option<usize>) {
        // Shown in menus right away; the decoder puts it back if the
        // track can't be played.
        self.hear();
        let Some(pick) = self.contents.select_track(kind, index) else {
            return;
        };
        self.send(Command::Select { kind, index, pick });
        if index.is_none() {
            self.show_cues();
        } else if kind != TrackKind::Subtitle && !self.is_live() {
            // Subtitles start with the packets kept of them, so the picture
            // plays on; the others start at the playhead. Live streams can't
            // seek; theirs starts with the next packet.
            self.seek(Seconds(self.position()));
        }
    }

    /// Adds the tracks of another file, so that the user can select them. Use
    /// it for subtitles or sound in a separate file.
    ///
    /// Returns the index of the first added track of this kind. Returns `None`
    /// if there is no such track. If the contents of the source are not known
    /// yet, this adds nothing and returns `None`.
    pub fn add_tracks(&mut self, mut tracks: Vec<Track>, kind: TrackKind) -> Option<usize> {
        self.hear();
        self.contents.info()?;
        for track in &mut tracks {
            track.index = self.shared.number_track();
        }
        self.contents.add_tracks(&tracks);
        let first = tracks
            .iter()
            .find(|track| track.kind == kind)
            .map(|track| track.index);
        self.send(Command::Add { tracks });
        first
    }

    /// Sets whether only the forced events of the current subtitles show.
    /// Forced events are the subtitles that must always show, for example for
    /// foreign lines.
    ///
    /// Returns `true` if this changed the setting. Returns `false` if it was
    /// already set, or if no subtitles are selected.
    pub fn show_forced(&mut self, alone: bool) -> bool {
        self.hear();
        let Some(pick) = self.contents.select_forced(alone) else {
            return false;
        };
        self.send(Command::Forced { alone, pick });
        self.show_cues();
        true
    }

    /// Tell the decode thread, waking it.
    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
        self.nudge();
        self.shared.ring();
    }

    /// Returns the number of the last seek. Each seek gets a new number, also
    /// a seek from a scrub, a step or a loop.
    pub fn serial(&self) -> u64 {
        self.shared.serial()
    }

    /// Connects the end of this sound to the start of the sound of `next`,
    /// with no gap.
    ///
    /// `next` must be paused and ready, see [`is_cued`](Self::is_cued). When
    /// the sound of this player ends, the mixer starts the sound of `next`. It
    /// then plays on, and you must call [`play`](Self::play) on `next`. `None`
    /// removes the connection. A player without a mixer has no connection.
    pub fn run_into(&self, next: Option<&Player>) {
        if let (Some(mixer), Some(audio)) = (&self.mixer, self.shared.audio()) {
            mixer.run_into(audio, next.and_then(|next| next.shared.audio().cloned()));
        }
    }

    /// Returns `true` if another player can run into this one: the source is
    /// open, the player does not wait for data, and sound is ready.
    pub fn is_cued(&self) -> bool {
        self.is_known()
            && !self.phase.is_waiting()
            && self.error().is_none()
            && self.shared.queued_audio() > 0.0
    }

    /// Returns the [`serial`](Self::serial) that the previous player had when
    /// its sound ran into this one. Returns `None` if that has not happened.
    pub fn previous_serial(&self) -> Option<u64> {
        let audio = self.shared.audio()?;
        audio.previous_serial()
    }

    /// Returns the subtitles to show since the last [`tick`](Self::tick), or
    /// since a later change, such as a seek or another delay.
    pub fn subtitles(&self) -> Showing {
        self.contents.showing()
    }

    /// Skips forward by a number of seconds, or back if it is negative.
    ///
    /// If keyframes are far apart, the player moves to the nearest keyframe in
    /// that direction, because it can show at once. If a seek or a step is not
    /// complete, skips add up. They then start from the place where that one
    /// ends.
    pub fn seek_by(&mut self, Seconds(delta): Seconds) {
        let go = self.moving.skip(delta, self.is_seeking());
        self.go(go);
    }

    /// Sets whether playback starts again at the end.
    pub fn set_looping(&mut self, looping: bool) {
        self.looping = looping;
    }

    /// Turns the previews for the seek bar on or off.
    ///
    /// When they are off, their decoder, pictures and thread are released at
    /// once. When they are on, their thread starts at the first request. This
    /// has no effect for streams.
    pub fn set_previews(&mut self, on: bool) {
        if !on {
            self.preview = None;
        } else if self.preview.is_none() && !self.network {
            let time = self.shared.time().clone();
            self.preview = Some(Preview::new(
                self.source.clone(),
                self.decoding.clone(),
                time,
                previews_from(&self.joined.cache),
                self.nudge.clone(),
            ));
        }
    }

    /// Mutes or unmutes the sound.
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        if let Some(audio) = self.shared.audio() {
            audio.set_muted(muted);
        }
    }

    /// Returns the delay of the sound against the picture, in seconds. A
    /// negative value means that the sound is earlier.
    pub fn audio_delay(&self) -> f64 {
        self.shared
            .audio()
            .map_or(0.0, |audio| f64::from(audio.delay()))
    }

    /// Sets the delay of the sound against the picture. With a negative delay,
    /// the sound is earlier.
    ///
    /// The delay is limited to [`MAX_AUDIO_DELAY`] in both directions. The
    /// sound continues without a change, and the picture and the playhead
    /// move.
    pub fn set_audio_delay(&mut self, Seconds(delay): Seconds) {
        if let Some(audio) = self.shared.audio() {
            let delay = delay.clamp(-MAX_AUDIO_DELAY, MAX_AUDIO_DELAY);
            audio.set_delay(delay as f32);
        }
    }

    /// Sets whether the sound plays on another device, such as a cast device.
    /// The player is then silent here. Call [`follow`](Self::follow) to keep
    /// the picture in time with that device.
    pub fn set_sound_elsewhere(&mut self, elsewhere: bool) {
        if let Some(audio) = self.shared.audio() {
            audio.set_elsewhere(elsewhere);
        }
    }

    /// Moves the picture to the sound of another device, which is now at
    /// `time`.
    ///
    /// The audio delay is added to `time`. The clock moves there slowly if the
    /// distance is at most half a second. For a larger distance, the player
    /// seeks. A paused player already seeks at 0.04 seconds.
    pub fn follow(&mut self, Seconds(time): Seconds) {
        let time = time + self.audio_delay();
        let off = (time - self.position()).abs();
        if off > FOLLOW_SEEK || (!self.is_playing() && off > FOLLOW_STILL) {
            self.seek(Seconds(time));
        } else {
            self.shared.clock().ease_to(time, self.shared.time().now());
        }
    }

    /// Returns the delay of the subtitles in seconds. A negative value means
    /// that they show earlier.
    pub fn subtitle_delay(&self) -> f64 {
        self.contents.timing().delay
    }

    /// Sets the delay of the subtitles. With a negative delay, they show
    /// earlier. The delay is limited to [`MAX_SUBTITLE_DELAY`] in both
    /// directions.
    pub fn set_subtitle_delay(&mut self, Seconds(delay): Seconds) {
        let mut timing = self.contents.timing();
        timing.delay = delay.clamp(-MAX_SUBTITLE_DELAY, MAX_SUBTITLE_DELAY);
        self.time_subtitles(timing);
    }

    /// Have the subtitles show at the times `timing` says.
    fn time_subtitles(&mut self, timing: CueTiming) {
        self.contents.set_timing(timing);
        self.show_cues();
        self.send(Command::Timing(timing));
    }

    /// Returns the factor for the times of the subtitles.
    pub fn subtitle_speed(&self) -> Speed {
        self.subtitle_speed
    }

    /// Sets the factor for the times of the subtitles, for subtitles that were
    /// made for another frame rate. The subtitle delay is added after it.
    pub fn set_subtitle_speed(&mut self, speed: Speed) {
        let whole = |speed: Speed| speed != Speed::AsTimed;
        let was = std::mem::replace(&mut self.subtitle_speed, speed);
        let mut timing = self.contents.timing();
        timing.set_speed(speed.ratio());
        self.time_subtitles(timing);
        if whole(was) != whole(speed) {
            let pick = self.contents.select_whole();
            self.send(Command::Whole {
                whole: whole(speed),
                pick,
            });
        }
    }

    /// Returns the playback speed. The value 1.0 is normal speed, and 2.0 is
    /// twice as fast.
    pub fn speed(&self) -> f64 {
        self.speed
    }

    /// Sets the playback speed of picture and sound. The pitch of the sound
    /// does not change.
    ///
    /// The speed is limited to the range from [`MIN_SPEED`] to [`MAX_SPEED`].
    pub fn set_speed(&mut self, speed: f64) {
        let speed = speed.clamp(MIN_SPEED, MAX_SPEED);
        self.speed = speed;
        self.shared.clock().set_rate(speed);
        if let Some(audio) = self.shared.audio() {
            audio.set_speed(speed as f32);
        }
    }

    /// Sets the volume. The value is limited to the range from 0.0 to
    /// [`MAX_VOLUME`]. Above 1.0, a limiter keeps the sound from distorting.
    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, MAX_VOLUME);
        if let Some(audio) = self.shared.audio() {
            audio.set_volume(self.volume);
        }
    }

    /// Returns the sound effects that are on.
    pub fn effects(&self) -> Effects {
        self.effects
    }

    /// Sets the sound effects that are on.
    ///
    /// Each one comes and goes in a tenth of a second, without a click. The
    /// dialogue boost is heard after the sound that is already decoded. This is
    /// less than a second, or up to three while silence is skipped.
    ///
    /// While silence is skipped, the picture is faster in a pause too, but
    /// [`speed`](Self::speed) stays the same. A live stream plays its pauses as
    /// long as they are.
    pub fn set_effects(&mut self, effects: Effects) {
        self.effects = effects;
        if let Some(audio) = self.shared.audio() {
            audio.set_effects(effects);
        }
    }

    /// Records the loudness that [`measure`](crate::loudness::measure) found
    /// for an audio track, to play the file as loud as other files if
    /// [`Effects::same_loudness`] is on.
    ///
    /// This does nothing if the tags of the file state the loudness, or if the
    /// file is not open yet.
    pub fn set_measured(&mut self, measured: Measured) {
        self.measured = Some(measured);
        self.hear();
        if self.contents.set_measured(measured) {
            self.nudge();
        }
    }

    /// Returns the loudness that was measured, now or when the file played
    /// before. The tags of the file can state another one, which is then used.
    pub fn measured(&self) -> Option<Measured> {
        self.measured
    }

    /// Hold the clock until enough data is ready again, as it ran `dry` or
    /// goes elsewhere.
    fn start_buffering(&mut self, dry: bool) {
        self.phase = Phase::Waiting {
            since: self.shared.time().now(),
            ended: self.phase.has_ended(),
            dry,
        };
        self.apply_running();
    }

    /// Start or hold the clock and the audio to match `playing`, whether it
    /// waits for data and whether it failed.
    fn apply_running(&self) {
        let running = self.is_playing() && !self.phase.is_waiting();
        if running {
            self.shared.clock().start();
        } else {
            self.shared.clock().pause();
        }
        if let Some(audio) = self.shared.audio() {
            match &self.mixer {
                Some(mixer) => mixer.set_playing(audio, running),
                None => audio.set_playing(running),
            }
        }
    }

    /// Note where the live edge is, while a live stream plays (`running`)
    /// at it.
    fn keep_live_edge(&mut self, running: bool) {
        if running && let Live::AtEdge { paused, .. } = self.live {
            self.live = Live::AtEdge {
                edge: Some((self.position(), self.shared.time().now())),
                paused,
            };
        }
    }

    /// Wakes the windows of the application, so that they look at this player
    /// again.
    pub fn nudge(&self) {
        self.nudge.nudge();
    }

    /// Returns `true` if the player changes without further calls, so that you
    /// must call [`tick`](Self::tick) regularly.
    ///
    /// This is the case while it plays, waits for data, or moves to another
    /// position. It is `false` after an error.
    pub fn is_changing(&self) -> bool {
        self.error().is_none()
            && (self.is_set_to_play() || self.phase.is_waiting() || self.moving.moves_on())
    }

    /// Moves the player to the frame that must be on screen now. Call it once
    /// each time you draw.
    ///
    /// It also starts and stops the wait for data, runs steps and skips that
    /// waited, and stops or loops at the end.
    pub fn tick(&mut self) -> Tick {
        self.hear();
        let tick = self.go_on();
        self.show_cues();
        tick
    }

    /// Go on to now, with all its decoder threads found out taken in (`tick`).
    fn go_on(&mut self) -> Tick {
        let mut tick = Tick::default();
        let Some(info) = self.info() else {
            // Still opening, unless it failed.
            tick.animate = self.error().is_none();
            return tick;
        };
        // The decoder stopped on an error: nothing more comes, and it stays
        // where it is.
        if self.error().is_some() {
            if self.shared.clock().is_running() {
                self.apply_running();
            }
            return tick;
        }
        self.start_partway();
        let serial = self.shared.serial();
        // Read before the frames due are taken: a frame queued before its
        // stream was said to end is taken with them, so a seek doesn't
        // stop waiting with the frame before it still shown.
        let ends = Ends {
            all: self.shared.eof(),
            video: self.shared.video_ended(),
        };
        let eof = ends.all;
        let has_audio = info.has_audio && self.shared.audio().is_some();
        let running = self.is_set_to_play() && !self.phase.is_waiting();
        self.keep_live_edge(running && info.live);
        // A step waiting for a seek or a step goes on at a tick after the
        // one that one's frame shows at: one onto a frame kept would show
        // its own at once, that one's never seen.
        let waited = self.moving.waits(self.is_seeking());
        let queued_frames = self.next_frame(running, &mut tick);
        Hooked::took_frames();
        let video_drained = queued_frames == Some(0);
        let current_pts = (self.on_screen.read().current.as_ref())
            .filter(|f| f.serial == serial)
            .map(|f| f.pts);

        if let Phase::Waiting { since, ended, .. } = self.phase {
            // Skips waiting go on from here, waiting again.
            if !self.moving.skips_wait()
                && self.done_waiting(&info, has_audio, ends, since, current_pts, queued_frames)
            {
                self.phase = if ended { Phase::Ended } else { Phase::Ready };
                self.apply_running();
            }
        } else if self.is_set_to_play()
            && eof
            && (!info.has_video || video_drained)
            && (!has_audio || self.shared.queued_audio() == 0.0)
        {
            if self.looping && !info.live {
                self.seek(Seconds(0.0));
            } else {
                self.phase = Phase::Ended;
                self.run = Run::Paused;
                self.apply_running();
            }
        } else if running && !eof && self.ran_dry(&info, has_audio, video_drained, current_pts) {
            log::debug!("{}: ran dry, buffering", self.stats.name);
            self.start_buffering(true);
        }
        if let Some(time) = self.moving.stepping_to()
            && self.stepped_to(time, ends.video)
        {
            self.moving.stepped();
        }
        // The step waiting goes, then the skips waiting from where it went,
        // once it has: each goes once.
        loop {
            let steps_on = (self.moving.next_step()).is_some_and(|to| self.steps_on(to));
            let Some(go) = self.moving.due(waited, self.is_seeking(), steps_on) else {
                break;
            };
            self.go(go);
        }

        self.note_started();
        self.keep_frames();
        (self.kept).fill(self.around(), &self.joined, |cache| {
            Prefetch::spawn(self.source.clone(), cache, self.decoding.clone())
        });
        // Moved on as it now plays, between ticks.
        let running = self.is_set_to_play() && !self.phase.is_waiting();
        self.on_screen.write().moves.run(running);
        tick.animate = self.is_set_to_play() || self.phase.is_waiting() || self.moving.moves_on();
        tick
    }

    /// Go where the stream asks to start, once it's open: unless it was
    /// sought as it opened, as to where it was left. A live one is there,
    /// its time starting where it opened, behind its live edge.
    fn start_partway(&mut self) {
        match self.contents.take_partway() {
            Some(Partway::At(time)) if self.shared.serial() == FIRST_SERIAL => {
                self.seek(Seconds(time));
            }
            Some(Partway::Behind(behind)) => {
                let edge = (behind, self.shared.time().now());
                self.live = Live::Behind { edge };
            }
            _ => {}
        }
    }

    /// The frame due now, if one is, shown in place of the one shown: the
    /// next if `running`. The one the last tick left on screen, if it's
    /// been taken off since, goes back in `tick`; and how many are queued,
    /// once the queue's there.
    fn next_frame(&mut self, running: bool, tick: &mut Tick) -> Option<usize> {
        // Freed once the queue's let go of: the decode thread waits on it.
        let mut passed = Vec::new();
        let Ticked {
            retired,
            shown,
            queued,
            gone,
        } = {
            let on_screen = &mut *self.on_screen.write();
            on_screen.moves.run(running);
            on_screen.tick(&self.shared, &mut passed, self.shared.time().now())
        };
        drop(passed);
        drop(gone);
        for (at, lateness, dropped) in shown {
            self.stats.record(at, lateness, dropped);
            self.recent.record(at, lateness, dropped);
        }
        tick.retired = retired;
        queued
    }

    /// Whether it has what it's waited for since `since`. Files play as
    /// soon as there is something to play; network streams wait for a
    /// little more so they don't stutter. A stream that has ended has
    /// nothing more to wait for, though the other plays on: past where the
    /// sound ends, or the picture.
    fn done_waiting(
        &self,
        info: &MediaInfo,
        has_audio: bool,
        ends: Ends,
        since: Instant,
        current_pts: Option<f64>,
        queued_frames: Option<usize>,
    ) -> bool {
        let video_ready = !info.has_video
            || ends.all
            || ends.video
            || (current_pts.is_some()
                && (queued_frames > Some(0) || !(self.network || self.shared.picture_waits())));
        let audio_ready = !has_audio
            || ends.all
            || self.shared.audio_ended()
            || if self.network {
                self.shared.queued_audio() >= STREAM_START_AUDIO_SECONDS
            } else {
                self.shared.queued_audio() > 0.0
            };
        let read_ahead_ready = !self.network
            || ends.all
            || self.shared.read_ahead() >= STREAM_START_SECONDS
            || self.shared.time().now().saturating_duration_since(since) >= STREAM_MAX_WAIT;
        video_ready && audio_ready && read_ahead_ready
    }

    /// Whether it ran dry, to hold the clock until data arrives again
    /// instead of playing on in silence with a frozen picture: its sound's
    /// queue empty, or once the sound has ended, its picture's, the frame
    /// shown `current_pts` long overdue. A file's frames come late as
    /// they're slow to decode, too, where it plays on, dropping some: only
    /// one that waits to be read runs dry.
    fn ran_dry(
        &self,
        info: &MediaInfo,
        has_audio: bool,
        video_drained: bool,
        current_pts: Option<f64>,
    ) -> bool {
        if has_audio && !self.shared.audio_ended() {
            self.shared.queued_audio() == 0.0
        } else {
            let frame_time = info.frame_rate.map_or(0.04, |fps| 1.0 / fps);
            video_drained
                && (self.network || self.shared.picture_waits())
                && current_pts.is_some_and(|pts| {
                    self.shared.clock().now() - pts > (2.0 * frame_time).max(0.5)
                })
        }
    }

    /// Returns the statistics of the playback.
    pub fn stats(&self) -> PlaybackStats {
        let (shown_fps, lateness) = self.recent.rate(self.shared.time().now());
        let queued_frames = self.shared.frame_count();
        let queued_audio = self.shared.queued_audio();
        PlaybackStats {
            shown_fps,
            shown: self.recent.total,
            dropped: self.recent.dropped,
            lateness,
            queued_frames,
            queued_audio,
            read_ahead: self.shared.read_ahead(),
        }
    }

    /// Returns when each frame of the last second was shown, the oldest first.
    pub fn shown_at(&self) -> Vec<Instant> {
        self.recent.shown.iter().map(|&(at, _)| at).collect()
    }

    /// Removes the cover art from the player and returns it, so that you can
    /// release it.
    pub fn take_cover(&mut self) -> Option<Arc<RenderImage>> {
        self.contents.take_cover()
    }

    /// Removes every picture that was possibly drawn, the cover art too, and
    /// returns them. Release them before you drop the player.
    pub fn take_pictures(&mut self) -> Vec<Picture> {
        let mut pictures = self.on_screen.write().take_pictures();
        pictures.extend(self.contents.take_cover().map(Picture::Image));
        pictures
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // Aborts a network connection or read that is still blocking.
        self.shared.stop();
        // The nudge that goes with it has a window divide the memory again, as it
        // leaves its cache next (`Files::needs_balance`).
        self.send(Command::Stop);
        if let (Some(mixer), Some(audio)) = (&self.mixer, self.shared.audio()) {
            mixer.remove_source(audio);
        }
    }
}

/// The frame on screen, and what moves it on: shared by the player's ticks
/// and what draws its frames off the main thread, where there's that,
/// which moves it on between them as frames come due.
#[derive(Default)]
pub(super) struct OnScreen {
    current: Option<VideoFrame>,
    moves: Moves,
    /// The last seek is a scrub: whatever it has decoded shows.
    scrubbing: bool,
    /// The frame the last tick left on screen, taken off since, which the
    /// window may have drawn: for the next tick to retire.
    retired: Option<Picture>,
    /// Those taken off after it, between ticks, each when: let go of a
    /// while after (`GONE_FOR`).
    gone: VecDeque<(Picture, Instant)>,
    /// Frames shown between ticks: when, how late, and how many were
    /// passed over for each.
    shown: Vec<(Instant, f64, u32)>,
    /// The look frames were last painted with: nothing is drawn off the main
    /// thread before that's known.
    #[cfg(target_os = "macos")]
    look: Option<Look>,
    /// The screen refreshes its frames were drawn for lately.
    #[cfg(target_os = "macos")]
    refreshes: Refreshes,
}

/// How the frame on screen moves on.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Moves {
    /// It stays.
    #[default]
    Still,
    /// To each frame as it comes due.
    On,
    /// Paused, to the clock's time all the same, as a frame step went on:
    /// to the last by then alone (`take_step`).
    Stepped,
}

impl Moves {
    /// It plays (`running`), or doesn't: a step paused stands.
    fn run(&mut self, running: bool) {
        match (running, *self) {
            (true, _) => *self = Self::On,
            (false, Self::On) => *self = Self::Still,
            (false, Self::Still | Self::Stepped) => {}
        }
    }

    /// A step is over.
    fn end_step(&mut self) {
        if *self == Self::Stepped {
            *self = Self::Still;
        }
    }
}

/// What moving on to the frame due did.
#[derive(Default)]
pub(super) struct Moved {
    /// The frame it took off screen.
    pub off: Option<Picture>,
    /// How late the frame it put on screen is, and how many it passed
    /// over, where that came due.
    pub shown: Option<(f64, u32)>,
    /// How many frames are queued, once the queue's there.
    pub queued: Option<usize>,
}

impl OnScreen {
    /// The picture on screen, and the one to retire, taken out of it.
    fn take_pictures(&mut self) -> Vec<Picture> {
        (self.current.take().map(|f| f.picture))
            .into_iter()
            .chain(self.retired.take())
            .collect()
    }

    /// Move on to the frame due in `shared`'s queue (`take`) at
    /// `shows_at`, when what it's drawn for goes on screen, or now where
    /// that isn't known; those passed over put in `passed`, to be let go
    /// of once the queue's free.
    pub(super) fn move_on(
        &mut self,
        shared: &Shared,
        passed: &mut Vec<VideoFrame>,
        shows_at: Option<Instant>,
    ) -> Moved {
        // A skip landed on a keyframe away from where it was asked to.
        if let Some(time) = shared.take_landed() {
            shared.clock().set(time);
        }
        let serial = shared.serial();
        let stale = self.current.as_ref().is_none_or(|f| f.serial != serial);
        let taken = shared.with_frames(|frames| {
            let now = (self.moves == Moves::On).then(|| match shows_at {
                Some(at) => shared.clock().at(at),
                None => shared.clock().now(),
            });
            let (next, popped) = if self.moves == Moves::Stepped && !stale {
                let ended = shared.video_ended();
                take_step(frames, shared.clock().now(), ended, passed)
            } else {
                let scrub = self.scrubbing.then(|| Scrubbed {
                    to: shared.clock().now(),
                    shown: self.current.as_ref().map(|f| f.pts),
                });
                take(frames, scrub, stale, now, passed)
            };
            (next, popped, now, frames.len())
        });
        let Some((next, popped, now, queued)) = taken else {
            return Moved::default();
        };
        let queued = Some(queued);
        let Some(next) = next else {
            if popped > 0 {
                // Room for another.
                shared.ring();
            }
            return Moved {
                queued,
                ..Moved::default()
            };
        };
        let shown = now
            .filter(|_| popped > 0)
            .map(|now| (now - next.pts, popped - 1));
        let off = self.current.replace(next).map(|f| f.picture);
        // Room for another.
        shared.ring();
        Moved { off, shown, queued }
    }

    /// Note what moving on between ticks did, `at`: the frame it took off
    /// screen kept for the next tick or to let go of, and the one shown
    /// for the console.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(super) fn note_between_ticks(&mut self, moved: Moved, at: Instant) {
        if let Some(off) = moved.off {
            if self.retired.is_none() {
                self.retired = Some(off);
            } else {
                self.gone.push_back((off, at));
            }
        }
        if let Some((lateness, dropped)) = moved.shown
            && self.shown.len() < SHOWN_NOTED
        {
            self.shown.push((at, lateness, dropped));
        }
    }

    /// Those taken off screen between ticks long enough by `now` to let go
    /// of, to be once it's unlocked.
    pub(super) fn let_go_of_gone(&mut self, now: Instant) -> Vec<Picture> {
        let mut gone = Vec::new();
        while let Some((_, at)) = self.gone.front()
            && now.saturating_duration_since(*at) >= GONE_FOR
        {
            gone.extend(self.gone.pop_front().map(|(picture, _)| picture));
        }
        gone
    }

    /// Move on to the frame due `now`, as a tick does. Hands back the frame
    /// the last tick left on screen, if it's been taken off since, the
    /// frames shown since, and how many are queued.
    fn tick(&mut self, shared: &Shared, passed: &mut Vec<VideoFrame>, now: Instant) -> Ticked {
        let moved = self.move_on(shared, passed, None);
        let mut shown = std::mem::take(&mut self.shown);
        shown.extend(
            moved
                .shown
                .map(|(lateness, dropped)| (now, lateness, dropped)),
        );
        let retired = match self.retired.take() {
            Some(earlier) => {
                // Never on screen at a tick: never drawn by the window.
                if let Some(off) = moved.off {
                    self.gone.push_back((off, now));
                }
                Some(earlier)
            }
            None => moved.off,
        };
        let gone = self.let_go_of_gone(now);
        Ticked {
            retired,
            shown,
            queued: moved.queued,
            gone,
        }
    }

    /// Put `frame` on screen at once, `now`, as moving on between ticks
    /// does: the one there taken off, unless it's the same picture.
    fn show(&mut self, frame: VideoFrame, now: Instant) {
        let same = (self.current.as_ref()).is_some_and(|f| f.picture.id() == frame.picture.id());
        let off = self.current.replace(frame).map(|f| f.picture);
        if !same {
            let moved = Moved {
                off,
                ..Moved::default()
            };
            self.note_between_ticks(moved, now);
        }
    }

    /// The frame on screen.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(super) fn current(&self) -> Option<&VideoFrame> {
        self.current.as_ref()
    }
}

/// Which of the streams of the seek shown its decoder said are queued to
/// their end, as a tick starts.
#[derive(Clone, Copy)]
struct Ends {
    /// Every frame and sample (`Shared::eof`).
    all: bool,
    /// Every frame, or none for as far as the demuxer reads ahead
    /// (`Shared::video_ended`).
    video: bool,
}

/// What a tick's moving on to the frame due did.
struct Ticked {
    /// The frame the last tick left on screen, taken off since.
    retired: Option<Picture>,
    /// The frames shown since: when, how late, and how many were passed
    /// over for each.
    shown: Vec<(Instant, f64, u32)>,
    /// How many frames are queued, once the queue's there.
    queued: Option<usize>,
    /// Frames taken off screen between ticks, to let go of.
    gone: Vec<Picture>,
}

/// Where a scrub goes, and the time of the frame shown, if one is.
#[derive(Clone, Copy, Debug)]
pub(super) struct Scrubbed {
    pub to: f64,
    pub shown: Option<f64>,
}

impl Scrubbed {
    /// Whether the frame at `pts` is nearer where it goes than the one
    /// shown.
    fn nearer(self, pts: f64) -> bool {
        (self.shown).is_none_or(|shown| (self.to - pts).abs() < (self.to - shown).abs())
    }
}

/// Take from `frames` the one to show: the latest while scrubbing, one on
/// its way (`VideoFrame::lead`) only where it's nearer where the `scrub`
/// goes than the frame shown; the first if what's shown is
/// `stale`, and while running the last due by `now`; with how many were
/// taken for being due. Those passed over go in `passed`, to be freed once
/// the queue's let go of, as freeing a picture can take a while.
fn take(
    frames: &mut VecDeque<VideoFrame>,
    scrub: Option<Scrubbed>,
    stale: bool,
    now: Option<f64>,
    passed: &mut Vec<VideoFrame>,
) -> (Option<VideoFrame>, u32) {
    let mut next = None;
    if let Some(scrub) = scrub {
        // A scrub queues only what is to be seen: the latest. Not one on
        // its way where the frame shown is nearer: its keyframe, as a move
        // back a little would show another shot, seconds back; nor a
        // frame of a scrub before, as the frame shown may be a later
        // one's, kept, and the picture would jump back and forth as a
        // drag holds still.
        let from = passed.len();
        passed.extend(frames.drain(..));
        let at = (passed[from..].iter()).rposition(|f| !f.lead || scrub.nearer(f.pts));
        next = at.map(|at| passed.remove(from + at));
    } else if stale {
        // After opening or seeking, show the first frame right away.
        next = frames.pop_front();
    }
    let mut popped = 0;
    if let Some(now) = now {
        while frames.front().is_some_and(|f| f.pts <= now) {
            passed.extend(std::mem::replace(&mut next, frames.pop_front()));
            popped += 1;
        }
    }
    (next, popped)
}

/// The frame a step on to `time` shows, once it's known to be the last by
/// then: the one after it is queued, or none is coming (`ended`); and how
/// many it took off the queue. Those before it are passed over unseen.
fn take_step(
    frames: &mut VecDeque<VideoFrame>,
    time: f64,
    ended: bool,
    passed: &mut Vec<VideoFrame>,
) -> (Option<VideoFrame>, u32) {
    let mut popped = 0;
    while frames.get(1).is_some_and(|f| f.pts <= time) {
        passed.extend(frames.pop_front());
        popped += 1;
    }
    let last = frames.front().is_some_and(|f| f.pts <= time) && (frames.len() > 1 || ended);
    let next = if last { frames.pop_front() } else { None };
    (next, popped + u32::from(last))
}

/// `seconds` as a wait: none for a time gone by, and the longest there is
/// for one further off than a `Duration` holds, as a hostile time base can
/// put a frame.
pub(super) fn wait_for(seconds: f64) -> Duration {
    Duration::try_from_secs_f64(seconds.max(0.0)).unwrap_or(Duration::MAX)
}

#[cfg(target_os = "macos")]
#[path = "player+macos.rs"]
pub mod os;
#[cfg(not(target_os = "macos"))]
#[path = "player+linux.rs"]
mod os;

/// What the telemetry window, and tests, ask of a player.
#[cfg(any(test, feature = "testing", debug_assertions))]
impl Player {
    /// Returns the cache of decoded frames. This is the cache of the file after
    /// [`share_frames`](Self::share_frames) joined it, and before that the
    /// player's own.
    pub fn frame_cache(&self) -> &Arc<FrameCache> {
        &self.joined.cache
    }

    /// Returns the state of the background work, for diagnostics.
    ///
    /// The first value is whether the decoding in advance is busy. The second
    /// value is whether the thread for previews runs, and whether its decoder
    /// is open. A value is `None` if that work was not started.
    #[cfg(debug_assertions)]
    pub fn background(&self) -> (Option<bool>, Option<(bool, bool)>) {
        (
            self.kept.prefetch.as_ref().map(Prefetch::is_busy),
            self.preview.as_ref().map(Preview::activity),
        )
    }
}

/// The frame cache previews look in first: the player's, `cache`, but where
/// a test says none. They keep their pictures while the player's open.
fn previews_from(cache: &Arc<FrameCache>) -> Option<&Arc<FrameCache>> {
    Hooked::previews_from_cache().then_some(cache)
}

/// The hooks a player calls: none, but in a test.
#[cfg(not(any(test, feature = "testing")))]
type Hooked = Unhooked;
#[cfg(any(test, feature = "testing"))]
use hooks::Hooked;

impl Hooks for Unhooked {}

/// What a player asks of a test.
trait Hooks {
    /// Whether its previews look in its frame cache first: they do.
    fn previews_from_cache() -> bool {
        true
    }

    /// A tick took the frames due, and is to see whether it has what it
    /// waits for.
    fn took_frames() {}
}

#[cfg(any(test, feature = "testing"))]
#[path = "tests/player_hooks.rs"]
pub mod hooks;

#[cfg(test)]
#[path = "tests/player.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/player_properties.rs"]
mod properties;

#[cfg(test)]
#[path = "tests/player_samples.rs"]
mod samples;
