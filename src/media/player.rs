use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

use gpui::RenderImage;
use parking_lot::Mutex;
use subtitles::Showing;

use super::audio::Mixer;
use super::clock::Time;
use super::decoder::{
    self, Around, Command, DecodeOptions, MediaInfo, Prefetch, Preview, Previewing, SeekMode,
    Shared, VideoFrame,
};
use super::filtering::SharedFilters;
use super::fitting::Speed;
use super::frame_cache::{self, Found, Made};
use super::moving::{Go, Moving};
use super::nudge::Nudge;
use super::picking::Wanted;
use super::picture::{Look, Picture, SharedTone};
use super::source::Source;
use super::tempo::{MAX_SPEED, MIN_SPEED};
use super::tracks::{Track, TrackKind};

/// Network streams start (and resume after running dry) once this many
/// seconds have been read ahead...
const STREAM_START_SECONDS: f64 = 1.0;
/// ...and this much audio is decoded.
const STREAM_START_AUDIO_SECONDS: f64 = 0.3;
/// Start anyway after this long if there is something to play, in case the
/// read-ahead estimate is off (timestamps jumping in a live stream, say).
const STREAM_MAX_WAIT: Duration = Duration::from_secs(3);
/// How near its live edge a live stream plays to be live, in seconds.
pub const LIVE_NEAR: f64 = 2.0;
/// How far back the console's frame rate and lateness look.
const RECENT: Duration = Duration::from_secs(1);
/// How long a frame taken off screen between ticks is held, the GPU still
/// drawing it maybe, before it's let go of.
const GONE_FOR: Duration = Duration::from_millis(250);
/// How far ahead of the frame shown a frame step goes on to it, rather
/// than seeking: some seconds of frames decoded on, at most what a seek
/// decodes from a keyframe.
const STEP_ON_MOST: f64 = 2.0;
/// The most frames shown between ticks that are noted for the console.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const SHOWN_NOTED: usize = 600;

#[derive(Clone)]
pub struct PlayerOptions {
    pub autoplay: bool,
    pub looping: bool,
    pub volume: f32,
    pub max_short_side: Option<u32>,
    pub hardware_decoding: bool,
    /// How much of a live stream but HLS is recorded to seek back in, in
    /// bytes: none, it isn't.
    pub live_recording: u64,
    /// The audio and subtitles to play as it opens.
    pub wanted: Wanted,
    /// How its block tone maps HDR, which its pictures are converted by;
    /// told what they are.
    pub tone: SharedTone,
    /// How its block has its frames deinterlaced and deblocked as they're
    /// decoded.
    pub filters: SharedFilters,
    /// Whether it fills its frame cache around the playhead while paused,
    /// a file's (`Prefetch`).
    pub prefetch: bool,
    /// Whether it makes pictures of its frames for where the pointer is
    /// along the seek bar, a file's (`Preview`).
    pub previews: bool,
    /// Where it and its decoder read the time.
    pub time: Time,
    /// What it nudges its app's windows by as it changes.
    pub nudge: Nudge,
}

/// What the view needs to do after advancing the player.
#[derive(Default)]
pub struct Tick {
    /// The frame that was on screen until now. If it was drawn, the GPU may
    /// still be using it (and an image is in gpui's atlas until released).
    pub retired: Option<Picture>,
    /// Keep redrawing every display frame.
    pub animate: bool,
}

/// The furthest the sound can be moved from the picture. While the stream
/// moved ahead starves, the demuxer reads the other that much further
/// ahead of it, within as many bytes as it holds for that.
pub const MAX_AUDIO_DELAY: f64 = 5.0;
/// The furthest subtitles can be moved from their times.
pub const MAX_SUBTITLE_DELAY: f64 = 60.0;
/// A picture following sound heard elsewhere seeks there once it is this
/// far off, in seconds; nearer, its clock eases there.
const FOLLOW_SEEK: f64 = 0.5;
/// A still picture following still sound seeks there once it is this far
/// off, in seconds, about a frame: a paused clock doesn't ease.
const FOLLOW_STILL: f64 = 0.04;

/// UI-thread handle to one playing file.
pub struct Player {
    source: Source,
    /// What it nudges its app's windows by as it changes.
    nudge: Nudge,
    /// How it decodes, as it was opened: its resolution limit among it.
    decoding: DecodeOptions,
    /// How its block tone maps HDR and filters frames, which its frames
    /// are made by.
    tone: SharedTone,
    filters: SharedFilters,
    /// Fills its frame cache around the playhead while paused: started
    /// once that's wanted, if it prefetches.
    prefetch: Option<Prefetch>,
    prefetches: bool,
    /// How it last told its cache it plays: at what speed after which
    /// seek, or not.
    told_playing: Option<(f64, u64)>,
    /// What it last told its cache it takes: frames made so, or none.
    /// `None` till it's told it anything, and once its cache let go of
    /// its frames by itself.
    told_takes: Option<Option<Made>>,
    /// What it last had its prefetch fill the cache around.
    told_around: Option<Around>,
    /// The seek it last had its cache's files balanced for, as it kept
    /// less than it wanted.
    balanced_for: u64,
    /// Pictures of its frames for where the pointer is along the seek
    /// bar, while they're on: a file's alone, as a stream isn't read
    /// twice.
    preview: Option<Preview>,
    shared: Arc<Shared>,
    commands: Sender<Command>,
    mixer: Option<Arc<Mixer>>,
    /// The frame on screen, shared with what draws its frames off the main
    /// thread, where there's that (`feed`).
    on_screen: Arc<Mutex<OnScreen>>,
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
    /// Seeked back from its live edge.
    Behind {
        /// Where the edge was as it was seeked back, and when: the edge
        /// moves on with the time.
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

/// How playback is going, for the console.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlaybackStats {
    /// Frames shown a second, over the last second.
    pub shown_fps: f64,
    /// Frames shown since the file opened.
    pub shown: u64,
    /// Frames decoded but never shown, since the file opened.
    pub dropped: u64,
    /// How late frames have been shown against the clock lately, on
    /// average, in seconds; early ones count against it.
    pub lateness: Option<f64>,
    /// Frames decoded and waiting to be shown.
    pub queued_frames: usize,
    /// Seconds of sound decoded and waiting to be heard.
    pub queued_audio: f64,
    /// Seconds read ahead of the playhead; infinite once all of it is.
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
    pub fn open(source: Source, mixer: Option<Arc<Mixer>>, options: PlayerOptions) -> Self {
        let volume = options.volume.clamp(0.0, 1.0);
        // Its file's frame cache is joined on its decode thread.
        let shared = Arc::new(
            Shared::caching(
                mixer.as_ref().map(|mixer| mixer.sample_rate()),
                volume,
                options.time.clone(),
                Arc::new(frame_cache::Place::waiting()),
            )
            .nudging(options.nudge.clone()),
        );
        let opened = options.time.now();
        if let (Some(mixer), Some(audio)) = (&mixer, shared.audio()) {
            mixer.add_source(audio.clone());
        }
        let name = source.name();
        let network = source.is_network();
        let (commands, receiver) = mpsc::channel();
        options.tone.forget_offered();
        let decoding = DecodeOptions {
            max_short_side: options.max_short_side,
            hardware: options.hardware_decoding,
            live_recording: options.live_recording,
        };
        let (tone, filters) = (options.tone.clone(), options.filters.clone());
        let preview = (options.previews && !network).then(|| {
            Preview::new(
                source.clone(),
                decoding,
                tone.clone(),
                options.time.clone(),
                previews_from(&shared),
            )
        });
        let on_screen = Arc::new(Mutex::new(OnScreen::default()));
        #[cfg(target_os = "macos")]
        let feed = Arc::new(os::PlayerFeed::new(shared.clone(), on_screen.clone()));
        let mut player = Self {
            source,
            nudge: options.nudge.clone(),
            decoding,
            tone,
            filters,
            prefetch: None,
            prefetches: options.prefetch && !network,
            told_playing: None,
            told_takes: None,
            told_around: None,
            balanced_for: 0,
            preview,
            stats: Stats::new(name, opened),
            recent: Recent::default(),
            network,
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
            },
            moving: Moving::default(),
            live: Live::AtEdge {
                edge: None,
                paused: false,
            },
            looping: options.looping,
            muted: false,
            volume,
            speed: 1.0,
            subtitle_speed: Speed::AsTimed,
        };
        // Its first frames are kept, paused.
        player.keep_frames();
        decoder::spawn(
            player.source.clone(),
            player.shared.clone(),
            decoding,
            options.wanted,
            receiver,
            (options.tone, options.filters),
        );
        // Opening, it changes by itself till it shows its first frame.
        player.nudge();
        player
    }

    /// What the file holds, once it is known: shared, not copied.
    pub fn info(&self) -> Option<Arc<MediaInfo>> {
        self.shared.info()
    }

    /// Whether it is known yet what the file holds.
    pub fn is_known(&self) -> bool {
        self.shared.info().is_some()
    }

    /// Whether the subtitles it opens with are picked: once the subtitle
    /// files beside it are found, after it's known.
    pub fn subtitles_settled(&self) -> bool {
        self.shared.subtitles_settled()
    }

    /// Pictures of the frames of the video track that plays, for where
    /// the pointer is along the seek bar, once that's known: none for a
    /// stream, nor without video, nor while they're off.
    pub fn previews(&self) -> Option<Previewing> {
        let preview = self.preview.as_ref()?;
        let info = self.info().filter(|info| info.has_video)?;
        let stream = info.selected(TrackKind::Video)?;
        let pick = self.shared.pick(TrackKind::Video);
        Some(preview.of(stream, pick, self.shared.start_offset()?, self.duration()))
    }

    pub fn has_video(&self) -> bool {
        self.shared.info().is_some_and(|i| i.has_video)
    }

    pub fn has_audio(&self) -> bool {
        self.shared.info().is_some_and(|i| i.has_audio)
    }

    /// How long until the next frame decoded is due, while it plays: for
    /// what ticks it on its own, to know when to again.
    pub fn until_next_frame(&self) -> Option<Duration> {
        if !self.is_set_to_play() || self.phase.is_waiting() {
            return None;
        }
        let frames = self.shared.frames()?;
        let next = frames.front()?;
        Some(wait_for(next.pts - self.shared.clock().now()))
    }

    pub fn error(&self) -> Option<String> {
        self.shared.error()
    }

    /// Say why it can't play, as a decoder thread that fails does, unless
    /// one has already: nothing more is shown.
    pub fn fail(&mut self, why: String) {
        self.shared.fail(why);
    }

    pub fn frame(&self) -> Option<Picture> {
        self.on_screen
            .lock()
            .current
            .as_ref()
            .map(|f| f.picture.clone())
    }

    /// When the frame on screen shows, on the media's timeline.
    pub fn frame_pts(&self) -> Option<f64> {
        self.on_screen.lock().current.as_ref().map(|f| f.pts)
    }

    /// When the frame on screen shows in its stream's time base, to decode
    /// it again (`still`).
    pub fn frame_timestamp(&self) -> Option<i64> {
        self.on_screen
            .lock()
            .current
            .as_ref()
            .and_then(|f| f.timestamp)
    }

    /// What draws its frames off the main thread, as each comes due.
    #[cfg(target_os = "macos")]
    pub fn feed(&self) -> Arc<os::PlayerFeed> {
        self.feed.clone()
    }

    /// What is playing.
    pub fn source(&self) -> &Source {
        &self.source
    }

    /// The resolution limit it was opened with.
    pub fn max_short_side(&self) -> Option<u32> {
        self.decoding.max_short_side
    }

    pub fn cover(&self) -> Option<Arc<RenderImage>> {
        self.shared.cover()
    }

    /// Whether it has looked for its cover art, found or not: till then,
    /// one may come.
    pub fn cover_known(&self) -> bool {
        self.shared.cover_known()
    }

    /// Whether it plays: it's set to, and hasn't failed, after which
    /// nothing more comes.
    pub fn is_playing(&self) -> bool {
        self.is_set_to_play() && !self.shared.has_failed()
    }

    /// Whether it failed while set to play.
    pub fn failed_playing(&self) -> bool {
        self.is_set_to_play() && self.shared.has_failed()
    }

    /// Waiting for data before (re)starting playback.
    pub fn is_buffering(&self) -> bool {
        self.phase.is_waiting() && self.error().is_none()
    }

    /// Whether a seek is on its way to its frame: it waits, the frame on
    /// screen from before it.
    pub fn is_seeking(&self) -> bool {
        self.is_buffering()
            && (self.on_screen.lock().current.as_ref())
                .is_some_and(|f| f.serial != self.shared.serial())
    }

    pub fn is_network(&self) -> bool {
        self.network
    }

    /// A live network stream, which has no duration.
    pub fn is_live(&self) -> bool {
        self.shared.info().is_some_and(|i| i.live)
    }

    /// A live stream that seeks within what its server keeps of it.
    pub fn seeks_back(&self) -> bool {
        self.shared.info().is_some_and(|i| i.seeks_back)
    }

    /// How far behind its live edge a live stream plays, in seconds; none
    /// for a file. Paused, or waiting for more, it falls behind.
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

    /// Play a live stream from where it is now, if it's behind.
    pub fn go_live(&mut self) {
        if self
            .behind_live()
            .is_some_and(|behind| behind > LIVE_NEAR || matches!(self.live, Live::Behind { .. }))
        {
            self.catch_up_live();
        }
    }

    pub fn is_looping(&self) -> bool {
        self.looping
    }

    pub fn is_muted(&self) -> bool {
        self.muted
    }

    /// The mixer its audio goes to, for opening another file in its place.
    pub fn mixer(&self) -> Option<Arc<Mixer>> {
        self.mixer.clone()
    }

    /// Play into `mixer` from now on, with what it has queued, as its
    /// window plays through another output.
    pub fn set_mixer(&mut self, mixer: Option<Arc<Mixer>>) {
        let same = match (&self.mixer, &mixer) {
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            (old, new) => old.is_none() && new.is_none(),
        };
        if same {
            return;
        }
        if let Some(audio) = self.shared.audio() {
            if let Some(old) = &self.mixer {
                old.remove_source(audio);
            }
            if let Some(new) = &mixer {
                new.add_source(audio.clone());
            }
        }
        self.mixer = mixer;
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn duration(&self) -> Option<f64> {
        self.shared.info().and_then(|i| i.duration)
    }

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

    /// Current audio level, 0..1.
    pub fn level(&self) -> f32 {
        self.shared.audio().map_or(0.0, |a| a.peak.load())
    }

    /// It played through to its end and stopped there, not looping:
    /// moving it anywhere, its end too, starts it over.
    pub fn has_played_out(&self) -> bool {
        self.phase.has_ended()
    }

    pub fn play(&mut self) {
        self.nudge();
        self.moving.play();
        self.on_screen.lock().stepping = false;
        let resting = self.shared.stir();
        if self.phase.has_ended() {
            self.seek(0.0);
        } else if matches!(self.live, Live::AtEdge { paused: true, .. }) {
            self.catch_up_live();
        } else if resting {
            // Its decoder wakes to play on after the frames queued, which
            // play meanwhile.
            self.send(Command::Wake);
        }
        if self.run == Run::Paused {
            self.run = Run::Playing { started: false };
        }
        self.apply_running();
        self.note_started();
        self.keep_frames();
    }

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

    /// Have its decoder ready to play or step on from the frame shown,
    /// as the pointer reaches the controls: woken where it rests, paused
    /// (`Shared::rests_now`), and kept from resting for a while.
    pub fn warm(&mut self) {
        // Played out, play seeks back to the start, waking it then.
        if self.shared.stir() && !self.phase.has_ended() {
            self.send(Command::Wake);
        }
    }

    /// What it shares with its decoder threads: its clock, its sound.
    #[cfg(test)]
    pub(in crate::media) fn shared(&self) -> &Shared {
        &self.shared
    }

    /// Rest after `after` paused, the frames kept going after resting
    /// `pictures`, for tests.
    #[cfg(test)]
    pub fn rest_after(&self, after: Duration, pictures: Duration) {
        self.shared.rest_after(after, pictures);
    }

    /// Let waking its decoder take `most` at most, for tests.
    #[cfg(test)]
    pub fn wake_within(&self, most: Duration) {
        self.shared.wake_within(most);
    }

    /// Have decoding each of its picture's packets take `each` at least,
    /// for tests.
    #[cfg(test)]
    pub fn slow_decoding(&self, each: Duration) {
        self.shared.slow_decoding(each);
    }

    /// Whether each of its threads that a test slowed waits for its time
    /// to move on, for tests (`Shared::taking`).
    #[cfg(test)]
    pub fn taking(&self) -> bool {
        self.shared.taking()
    }

    /// Whether its decoder rests, for tests.
    #[cfg(test)]
    pub fn is_resting(&self) -> bool {
        self.shared.is_resting()
    }

    /// Never let its decoder rest, `awake`, while its block casts; or let
    /// it rest again once paused a while.
    pub fn stay_awake(&self, awake: bool) {
        self.shared.stay_awake(awake);
    }

    /// It's playing, and has moved since it was set to: not just set to
    /// play while what it plays from isn't there yet.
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

    /// Seek to exactly `time`.
    pub fn seek(&mut self, time: f64) {
        self.seek_to(time, SeekMode::Exact);
    }

    /// Go to exactly `time`, a frame step: on from the frame shown where
    /// it's a little ahead, without a seek (`step_on`); else a seek. While
    /// a seek or another step is on its way, once its frame shows: steps
    /// pressed faster than they land each show a frame then, where each
    /// let go of the seek before it and none showed till they stopped.
    /// Another seek lets go of it.
    pub fn step_to(&mut self, time: f64) {
        self.nudge();
        // Skips waiting are where it steps from (`seeking_to`).
        let steps_on = self.steps_on(time);
        let go = self.moving.step(time, self.is_seeking(), steps_on);
        self.go(go);
    }

    /// Whether it can step on to `time` without a seek: as a paused player
    /// that has what it plays from, where it's ahead of the frame shown by
    /// no more than `STEP_ON_MOST`. Not from a scrub's (`Moving::step`).
    fn steps_on(&self, time: f64) -> bool {
        let ahead = (self.on_screen.lock().current.as_ref())
            .filter(|f| f.serial == self.shared.serial())
            .is_some_and(|f| time > f.pts && time - f.pts <= STEP_ON_MOST);
        ahead && !self.is_set_to_play() && !self.is_live() && matches!(self.phase, Phase::Ready)
    }

    /// Step on to `time` without a seek (`steps_on`). The clock is set to
    /// it, and the frames queued or decoded on to it are passed over to the
    /// last by then, the one a seek to it shows (`take_step`); the sound
    /// before it too, queued or decoded on to.
    fn step_on(&mut self, time: f64) {
        // A decoder resting wakes to decode on after the frames queued,
        // stepped on to meanwhile.
        if self.shared.stir() {
            self.send(Command::Wake);
        }
        self.shared.clock().set(time);
        if let Some(audio) = self.shared.audio() {
            audio.pass_over(time);
        }
        self.on_screen.lock().stepping = true;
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
    /// next queued is past it, or none is coming.
    fn stepped_to(&self, time: f64) -> bool {
        let next = self
            .shared
            .frames()
            .and_then(|frames| frames.front().map(|f| f.pts));
        next.is_some_and(|pts| pts > time) || self.shared.video_ended()
    }

    /// Where a seek on its way goes, while it is: the step waiting for it,
    /// else its own time; or where a step goes on to, till its frame
    /// shows; and on from there by the skips waiting.
    pub fn seeking_to(&self) -> Option<f64> {
        (self.moving).seeking_to(self.is_seeking(), self.position(), |to| self.within(to))
    }

    /// Show `time` while the slider is dragged, with nothing read ahead and
    /// no sound: the frame there once it's decoded, and, far past the
    /// keyframe it decodes from, that keyframe first where it's nearer
    /// than the frame shown. One while a scrub's on its way to its frame
    /// goes once that shows, the latest going. A `seek` once it's let go
    /// plays on from there.
    pub fn scrub(&mut self, time: f64) {
        self.seek_to(time, SeekMode::Scrub);
    }

    fn seek_to(&mut self, time: f64, mode: SeekMode) {
        self.moving.let_go();
        self.go_to(time, mode);
    }

    /// Seek to `time` as `mode` says, with what moves it noted already.
    fn go_to(&mut self, time: f64, mode: SeekMode) {
        self.on_screen.lock().stepping = false;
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
        let kept = self.kept(time, mode, serial);
        let (time, mode) = match &kept {
            Some(_) if mode == SeekMode::Scrub => (time, mode),
            Some((to, _)) => (*to, SeekMode::Exact),
            None => {
                self.prefetch_around(None);
                (time, mode)
            }
        };
        self.phase = Phase::Ready;
        // A scrub waits for nothing: it has no sound, and plays on only
        // after a seek.
        let scrub = mode == SeekMode::Scrub;
        self.moving.sought(scrub);
        self.on_screen.lock().scrubbing = scrub;
        if scrub {
            self.apply_running();
        } else {
            self.start_buffering();
        }
        let from = self.shared.clock().now();
        self.shared.subtitles().seeked(from, time);
        self.shared.clock().set(time);
        let sent = match kept {
            Some((_, found)) => {
                let now = self.shared.time().now();
                self.on_screen.lock().show(found.shown(serial), now);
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
    fn kept(&mut self, time: f64, mode: SeekMode, serial: u64) -> Option<(f64, Found)> {
        self.keep_frames();
        if !self.keeps_frames() {
            return None;
        }
        let cache = self.shared.cache()?;
        let (made, taker) = (self.made(), self.shared.taker());
        let exact = || (cache.find_for(taker, made, time, serial)).map(|found| (time, found));
        match mode {
            SeekMode::Exact | SeekMode::Scrub => exact(),
            SeekMode::Skip { forward } => {
                (cache.land_for(taker, made, time, forward, serial)).or_else(exact)
            }
            SeekMode::Live => None,
        }
    }

    /// How its frames are made now: of the latest pick of a video track,
    /// converted as its block has them.
    fn made(&self) -> Made {
        Made {
            pick: self.shared.pick(TrackKind::Video),
            look: Look::of(&self.tone),
        }
    }

    /// Whether it keeps the frames it decodes now: paused, or playing
    /// beside another player of the file, for that one to show too; its
    /// video shown as decoded, not filtered, and not live, as far as it's
    /// known.
    fn keeps_frames(&self) -> bool {
        (!self.is_set_to_play() || self.shared.cache().is_some_and(|cache| cache.shared()))
            && !self.filters.get().any()
            && (self.info()).is_none_or(|info| info.has_video && !info.live)
    }

    /// Keep the frames it decodes, made as they are now, if it does now,
    /// telling the cache how it plays; else let go of those kept.
    fn keep_frames(&mut self) {
        // None till its decode thread joins its file's cache, which takes
        // its frames from then on, if it keeps them.
        let Some(cache) = self.shared.cache() else {
            let made = self.keeps_frames().then(|| self.made());
            self.shared.place().take_once_joined(made);
            return;
        };
        cache.drawn_now();
        // Told only what changed: each tick of each block tells it.
        if self.shared.place().was_closed() {
            (self.told_takes, self.told_playing) = (None, None);
        }
        let taker = self.shared.taker();
        let takes = self.keeps_frames().then(|| self.made());
        let mut told = false;
        if self.told_takes != Some(takes) {
            self.told_takes = Some(takes);
            told = true;
            match takes {
                Some(made) => cache.open_for(taker, made),
                None => cache.close_for(taker),
            }
        }
        if takes.is_some() {
            let playing = self
                .is_set_to_play()
                .then(|| (self.speed, self.shared.serial()));
            if playing != self.told_playing {
                self.told_playing = playing;
                told = true;
                cache.play_for(taker, playing.map(|(speed, _)| speed), self.position());
            }
        } else {
            self.told_playing = None;
            self.prefetch_around(None);
        }
        // Over their budget, the caches of players wanted more now keep
        // more: of one playing, or one keeping less than it wants that
        // seeks, as it's drawn later than those that don't.
        let seek = self.shared.serial();
        if told || (cache.is_short() && self.balanced_for != seek) {
            self.balanced_for = seek;
            self.shared.place().balance();
        }
    }

    /// What to fill the cache around: the playhead, while it keeps frames
    /// paused and nothing's on its way, a seek it waits on, a step or a
    /// scrub.
    /// The seek a frame kept was shown for isn't waited on: what's around
    /// it is wanted more.
    fn around(&self) -> Option<Around> {
        if !self.prefetches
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
            taker: self.shared.taker(),
            seek: self.shared.serial(),
            stream: info.selected(TrackKind::Video)?,
            made: self.made(),
            start: self.shared.start_offset()?,
            end: self.duration(),
        })
    }

    /// Fill the cache around `around`, or nothing: started the first time
    /// there's something to fill.
    fn prefetch_around(&mut self, around: Option<Around>) {
        if around.is_some()
            && self.prefetch.is_none()
            && let Some(cache) = self.shared.cache()
        {
            self.prefetch = Some(Prefetch::spawn(
                self.source.clone(),
                cache,
                self.decoding,
                (self.tone.clone(), self.filters.clone()),
            ));
        }
        if let Some(prefetch) = &self.prefetch
            && around != self.told_around
        {
            self.told_around = around;
            prefetch.want(around);
        }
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
        self.start_buffering();
        self.shared.subtitles().clear();
        let time = self.position();
        self.send(Command::Seek {
            time,
            serial,
            mode: SeekMode::Live,
        });
    }

    /// Decode the frame on screen again, for a paused player whose frames
    /// are now converted differently (a new gamma). It stays on screen
    /// until the new one is ready. While a seek is on its way, the one on
    /// screen is from before it: the frame decoded again is the one the
    /// seek goes to, or the step waiting for it.
    pub fn refresh(&mut self) {
        // A live stream's picture comes again soon enough, and it'd leave
        // the live edge.
        if self.is_live() {
            return;
        }
        // Those kept were converted as before.
        if let Some(cache) = self.shared.cache() {
            cache.close_for(self.shared.taker());
            (self.told_takes, self.told_playing) = (None, None);
        }
        let shown = || self.frame_pts();
        if let Some(time) = self.seeking_to().or_else(shown) {
            self.seek(time);
        }
    }

    /// Play another track, or turn subtitles off (`None`). The new track is
    /// read from the playhead; until it is, the picture on screen stays.
    pub fn select_track(&mut self, kind: TrackKind, index: Option<usize>) {
        // Shown in menus right away; the decoder puts it back if the
        // track can't be played.
        let Some(pick) = self.shared.select_track(kind, index) else {
            return;
        };
        self.send(Command::Select { kind, index, pick });
        if index.is_none() {
            self.shared.subtitles().clear();
        } else if kind != TrackKind::Subtitle && !self.is_live() {
            // Subtitles start with the packets kept of them, so the picture
            // plays on; the others start at the playhead. Live streams can't
            // seek; theirs starts with the next packet.
            self.seek(self.position());
        }
    }

    /// Add `tracks`, another file's, to those to pick from: subtitles or
    /// sound from a file of its own. The index of the first of `kind`
    /// among them, unless what plays isn't known yet, or it has none.
    pub fn add_tracks(&mut self, mut tracks: Vec<Track>, kind: TrackKind) -> Option<usize> {
        if !self.shared.add_tracks(&mut tracks) {
            return None;
        }
        let first = tracks
            .iter()
            .find(|track| track.kind == kind)
            .map(|track| track.index);
        self.send(Command::Add { tracks });
        first
    }

    /// Show the forced events of the subtitles showing alone, or all of
    /// them; they start again with the packets kept of them. Whether that
    /// changes how they show.
    pub fn show_forced(&mut self, alone: bool) -> bool {
        let Some(pick) = self.shared.select_forced(alone) else {
            return false;
        };
        self.send(Command::Forced { alone, pick });
        // Those showing may not be forced; forced ones still show whole.
        if alone {
            self.shared.subtitles().clear();
        }
        true
    }

    /// Tell the decode thread, waking it.
    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
        self.nudge();
        self.shared.ring();
    }

    /// How many times the decode thread has waited for something to do.
    #[cfg(test)]
    pub(super) fn decoder_waits(&self) -> u64 {
        self.shared.waits()
    }

    /// Whether its decoder has queued what's due now, or it failed: the
    /// frame to show, and the sound to hear in the `next` of its time,
    /// up to half a second of it; or the end of either; or, both ended
    /// as it plays, its word that all of it is queued. For a test, to
    /// move its time on only once it has, however long the machine takes.
    #[cfg(test)]
    pub fn has_what_is_due(&self, next: std::time::Duration) -> bool {
        if self.error().is_some() {
            return true;
        }
        // A thread a test slowed takes its time: it has all it can till
        // its time moves on.
        if self.shared.taking() {
            return true;
        }
        // Its server, a test's, holds the rest back: it has all it can
        // until it's let go on, and runs dry, as a stream does.
        if let Source::Url(url) = &self.source
            && crate::testing::holds_back(url)
        {
            return true;
        }
        let Some(info) = self.info() else {
            return false;
        };
        let shared = &self.shared;
        // All of it is queued: what's left plays out.
        if shared.eof() {
            return true;
        }
        let picture_ended = !info.has_video || shared.video_ended();
        let sound_ended = !info.has_audio || shared.audio().is_none() || shared.audio_ended();
        // Both ended, all of it is read: while either has nothing queued,
        // the demuxer reads on. The decoder says all of it is queued at
        // the end of the round it ended the last in, and the player plays
        // out by that. Nothing else is due till then: its time moved on
        // meanwhile, it would play on past its end. Paused, its time
        // doesn't move it, and a decoder resting doesn't say it.
        if picture_ended && sound_ended && self.is_playing() {
            return false;
        }
        // Frames queued for the seek before it are none of its.
        let queued_until = (shared.frames()).and_then(|frames| frames.back().map(|f| f.pts));
        let video =
            picture_ended || queued_until.is_some_and(|until| until >= shared.clock().now());
        // As much as plays in it, at its speed.
        let heard = (next.as_secs_f64() * shared.clock().rate().max(1.0)).min(0.5);
        let audio = sound_ended || shared.queued_audio() >= heard.max(f64::MIN_POSITIVE);
        video && audio
    }

    /// Once its decoder has looked again at all it has to do, or failed:
    /// for a test that changed what it goes by, such as the time.
    #[cfg(test)]
    pub fn decoder_looked_again(&self) {
        let looked = self.shared.ring_to_look_again();
        crate::testing::until(|| looked() || self.error().is_some());
    }

    /// Have picking the subtitles it opens with take `by` at least, once
    /// it's found they aren't chosen, for tests.
    #[cfg(test)]
    pub(in crate::media) fn slow_picking(&self, by: Duration) {
        self.shared.slow_picking(by);
    }

    /// How many of its pictures were made apart from where their frames
    /// decoded, for tests.
    #[cfg(test)]
    pub(in crate::media) fn made_apart(&self) -> usize {
        self.shared.made_apart()
    }

    /// Give the file `chapters` in place of its own, once it's known, as
    /// none in `ignore/` over a minute long has an intro or credits.
    #[cfg(test)]
    pub fn set_chapters(&self, chapters: Vec<super::chapters::Chapter>) {
        self.shared.set_chapters(chapters);
    }

    /// Have it shown as video with alpha, once its info's known.
    #[cfg(all(test, target_os = "macos"))]
    pub fn set_alpha(&self) {
        self.shared.set_alpha();
    }

    /// Counts its seeks: each, a scrub's, a step's and a loop's too, is
    /// another, as a block's cues see (`api::events::cues`).
    pub fn serial(&self) -> u64 {
        self.shared.serial()
    }

    /// Run its sound straight into `next`'s as its file's sound runs out:
    /// `next`, waiting till then, is heard from that moment, with no gap,
    /// and plays its sound from then on, till it's played itself. Or into
    /// nothing.
    pub fn run_into(&self, next: Option<&Player>) {
        let Some(audio) = self.shared.audio() else {
            return;
        };
        let then = next.and_then(|next| next.shared.audio().cloned());
        let before = std::mem::replace(&mut *audio.then.lock(), then);
        drop(before);
    }

    /// Whether it's ready to be run into: open and waiting for nothing,
    /// its sound queued.
    pub fn is_cued(&self) -> bool {
        self.is_known()
            && !self.phase.is_waiting()
            && self.error().is_none()
            && self.shared.queued_audio() > 0.0
    }

    /// Where the player before it ran into it, its sound playing though it
    /// waits: that one's seek as it ran out (`serial`). None till it has.
    pub fn run_into_from(&self) -> Option<u64> {
        let audio = self.shared.audio()?;
        audio
            .run_into
            .load(Ordering::Acquire)
            .then(|| audio.run_into_from.load(Ordering::Relaxed))
    }

    /// The times of the frames decoded for the last seek and not yet shown.
    #[cfg(test)]
    pub(super) fn queued(&self) -> Vec<f64> {
        let Some(frames) = self.shared.frames() else {
            return Vec::new();
        };
        frames.iter().map(|frame| frame.pts).collect()
    }

    /// Whether the decode thread has got to the last seek, starting its
    /// queue.
    #[cfg(test)]
    pub(super) fn seek_started(&self) -> bool {
        self.shared.frames().is_some()
    }

    /// The subtitles showing now.
    /// Seeks keep the cues decoded around the playhead, so going back a
    /// frame keeps them on screen.
    pub fn subtitles(&self) -> Showing {
        let now = self.shared.clock().now();
        self.shared.subtitles().showing(now)
    }

    /// Skip some seconds forward or back. Where keyframes are far apart, it
    /// lands on the nearest one its way, which shows at once, rather than
    /// decoding everything up to the time asked for. While a seek or step
    /// is on its way, skips add up, going from where it lands once its
    /// frame shows: skips pressed faster than they land each show a frame,
    /// where each let go of the seek before it and none showed till they
    /// stopped.
    pub fn seek_by(&mut self, delta: f64) {
        let go = self.moving.skip(delta, self.is_seeking());
        self.go(go);
    }

    pub fn set_looping(&mut self, looping: bool) {
        self.looping = looping;
    }

    /// Turn its previews on or off. Off, they stop at once, letting go of
    /// their decoder, pictures and thread, and it has none till they're
    /// on again; on, they start once a spot's asked for.
    pub fn set_previews(&mut self, on: bool) {
        if !on {
            self.preview = None;
        } else if self.preview.is_none() && !self.network {
            let tone = self.tone.clone();
            let time = self.shared.time().clone();
            self.preview = Some(Preview::new(
                self.source.clone(),
                self.decoding,
                tone,
                time,
                previews_from(&self.shared),
            ));
        }
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        if let Some(audio) = self.shared.audio() {
            audio.muted.store(muted, Ordering::Relaxed);
        }
    }

    /// How much later than the picture the sound is heard, in seconds
    /// (negative: earlier).
    pub fn audio_delay(&self) -> f64 {
        self.shared
            .audio()
            .map_or(0.0, |audio| f64::from(audio.delay.load()))
    }

    /// Hear the sound `delay` seconds after the picture (negative: before
    /// it), up to `MAX_AUDIO_DELAY` either way. The sound plays on as it
    /// was; the picture, and the playhead with it, moves against it.
    pub fn set_audio_delay(&mut self, delay: f64) {
        if let Some(audio) = self.shared.audio() {
            let delay = delay.clamp(-MAX_AUDIO_DELAY, MAX_AUDIO_DELAY);
            audio.delay.store(delay as f32);
        }
    }

    /// Hear the sound elsewhere, on a device a cast sends it to, or here
    /// again. While it's elsewhere, the picture follows it (`follow`).
    pub fn set_sound_elsewhere(&mut self, elsewhere: bool) {
        if let Some(audio) = self.shared.audio() {
            audio.elsewhere.store(elsewhere, Ordering::Relaxed);
        }
    }

    /// Whether the sound is heard elsewhere.
    #[cfg(test)]
    pub fn is_sound_elsewhere(&self) -> bool {
        self.shared
            .audio()
            .is_some_and(|audio| audio.elsewhere.load(Ordering::Relaxed))
    }

    /// Keep the picture with sound heard elsewhere, now at `time`: as the
    /// audio delay says, eased there, or sought where it's far off or
    /// both are still.
    pub fn follow(&mut self, time: f64) {
        let time = time + self.audio_delay();
        let off = (time - self.position()).abs();
        if off > FOLLOW_SEEK || (!self.is_playing() && off > FOLLOW_STILL) {
            self.seek(time);
        } else {
            self.shared.clock().ease_to(time, self.shared.time().now());
        }
    }

    /// How much later than their times subtitles show, in seconds
    /// (negative: earlier).
    pub fn subtitle_delay(&self) -> f64 {
        self.shared.subtitles().delay
    }

    /// Show subtitles `delay` seconds after their times (negative: before),
    /// up to `MAX_SUBTITLE_DELAY` either way.
    pub fn set_subtitle_delay(&mut self, delay: f64) {
        self.shared.subtitles().delay = delay.clamp(-MAX_SUBTITLE_DELAY, MAX_SUBTITLE_DELAY);
    }

    /// What the subtitles' times are multiplied by to show: as they're
    /// timed, or from the frame rate they were timed for to the video's.
    pub fn subtitle_speed(&self) -> Speed {
        self.subtitle_speed
    }

    /// Show subtitles at their times multiplied by `speed`'s ratio, then
    /// their delay. The video's own, sped, are read whole, as a file's
    /// are, as they show sooner or later than their packets come.
    pub fn set_subtitle_speed(&mut self, speed: Speed) {
        let whole = |speed: Speed| speed != Speed::AsTimed;
        let was = std::mem::replace(&mut self.subtitle_speed, speed);
        self.shared.subtitles().set_speed(speed.ratio());
        if whole(was) != whole(speed) {
            let pick = self.shared.select_whole();
            self.send(Command::Whole {
                whole: whole(speed),
                pick,
            });
        }
    }

    /// How fast it plays: 1 at its own speed, 2 twice as fast.
    pub fn speed(&self) -> f64 {
        self.speed
    }

    /// Play at `speed`, from `MIN_SPEED` to `MAX_SPEED`, from now on: the
    /// picture and the sound with it, which keeps its pitch.
    pub fn set_speed(&mut self, speed: f64) {
        let speed = speed.clamp(MIN_SPEED, MAX_SPEED);
        self.speed = speed;
        self.shared.clock().set_rate(speed);
        if let Some(audio) = self.shared.audio() {
            audio.speed.store(speed as f32);
        }
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
        if let Some(audio) = self.shared.audio() {
            audio.volume.store(self.volume);
        }
    }

    /// Hold the clock until enough data is ready again.
    fn start_buffering(&mut self) {
        self.phase = Phase::Waiting {
            since: self.shared.time().now(),
            ended: self.phase.has_ended(),
        };
        self.apply_running();
    }

    /// Start or hold the clock and the audio to match `playing` and whether
    /// it waits for data.
    fn apply_running(&self) {
        let running = self.is_set_to_play() && !self.phase.is_waiting();
        if running {
            self.shared.clock().start();
        } else {
            self.shared.clock().pause();
        }
        if let Some(audio) = self.shared.audio() {
            match &self.mixer {
                Some(mixer) => mixer.set_playing(audio, running),
                None => audio.playing.store(running, Ordering::Relaxed),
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

    /// Nudge its app's windows to look at it again.
    pub fn nudge(&self) {
        self.nudge.nudge();
    }

    /// Whether it changes by itself, to be ticked on: set to play,
    /// waiting for what it's to show, as it does from opening till its
    /// first frame, or on its way to a time. Not once it failed.
    pub fn changes(&self) -> bool {
        self.error().is_none()
            && (self.is_set_to_play() || self.phase.is_waiting() || self.moving.moves_on())
    }

    /// Advance to the frame that should be on screen now. Call once per render.
    pub fn tick(&mut self) -> Tick {
        let mut tick = Tick::default();
        let Some(info) = self.info() else {
            // Still opening, unless it failed.
            tick.animate = self.error().is_none();
            return tick;
        };
        // The decoder stopped on an error: nothing more comes.
        if self.error().is_some() {
            return tick;
        }
        let serial = self.shared.serial();
        let eof = self.shared.eof();
        let has_audio = info.has_audio && self.shared.audio().is_some();
        let running = self.is_set_to_play() && !self.phase.is_waiting();
        self.keep_live_edge(running && info.live);
        // A step waiting for a seek or a step goes on at a tick after the
        // one that one's frame shows at: one onto a frame kept would show
        // its own at once, that one's never seen.
        let waited = self.moving.waits(self.is_seeking());
        let queued_frames = self.next_frame(running, &mut tick);
        let video_drained = queued_frames == Some(0);
        let current_pts = (self.on_screen.lock().current.as_ref())
            .filter(|f| f.serial == serial)
            .map(|f| f.pts);

        if let Phase::Waiting { since, ended } = self.phase {
            // Skips waiting go on from here, waiting again.
            if !self.moving.skips_wait()
                && self.done_waiting(&info, has_audio, eof, since, current_pts, queued_frames)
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
                self.seek(0.0);
            } else {
                self.phase = Phase::Ended;
                self.run = Run::Paused;
                self.apply_running();
            }
        } else if running
            && self.network
            && !eof
            && self.ran_dry(&info, has_audio, video_drained, current_pts)
        {
            log::debug!("{}: stream ran dry, buffering", self.stats.name);
            self.start_buffering();
        }
        if let Some(time) = self.moving.stepping_to()
            && self.stepped_to(time)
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
        self.prefetch_around(self.around());
        // Moved on as it now plays, between ticks.
        self.on_screen.lock().running = self.is_set_to_play() && !self.phase.is_waiting();
        tick.animate = self.is_set_to_play() || self.phase.is_waiting() || self.moving.moves_on();
        tick
    }

    /// The frame due now, if one is, shown in place of the one shown: the
    /// next if `running`. The one the last tick left on screen, if it's
    /// been taken off since, goes back in `tick`; and how many are queued,
    /// once the queue's there.
    fn next_frame(&mut self, running: bool, tick: &mut Tick) -> Option<usize> {
        // Freed once the queue's let go of: the decode thread waits on it.
        let mut passed = Vec::new();
        let mut on_screen = self.on_screen.lock();
        on_screen.running = running;
        let Ticked {
            retired,
            shown,
            queued,
            gone,
        } = on_screen.tick(&self.shared, &mut passed, self.shared.time().now());
        drop(on_screen);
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
        eof: bool,
        since: Instant,
        current_pts: Option<f64>,
        queued_frames: Option<usize>,
    ) -> bool {
        let video_ready = !info.has_video
            || eof
            || self.shared.video_ended()
            || (current_pts.is_some() && (!self.network || queued_frames > Some(0)));
        let audio_ready = !has_audio
            || eof
            || self.shared.audio_ended()
            || if self.network {
                self.shared.queued_audio() >= STREAM_START_AUDIO_SECONDS
            } else {
                self.shared.queued_audio() > 0.0
            };
        let read_ahead_ready = !self.network
            || eof
            || self.shared.read_ahead() >= STREAM_START_SECONDS
            || self.shared.time().now().saturating_duration_since(since) >= STREAM_MAX_WAIT;
        video_ready && audio_ready && read_ahead_ready
    }

    /// Whether a network stream ran dry, to hold the clock until data
    /// arrives again instead of playing on in silence with a frozen
    /// picture: its sound's queue empty, or once the sound has ended, its
    /// picture's, the frame shown `current_pts` long overdue.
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
                && current_pts.is_some_and(|pts| {
                    self.shared.clock().now() - pts > (2.0 * frame_time).max(0.5)
                })
        }
    }

    /// How playback is going, for the console.
    pub fn stats(&self) -> PlaybackStats {
        let (shown_fps, lateness) = self.recent.rate(self.shared.time().now());
        let queued_frames = self.shared.frames().map_or(0, |frames| frames.len());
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

    /// Take its cover art, if any, to show on or let go of.
    pub fn take_cover(&mut self) -> Option<Arc<RenderImage>> {
        self.shared.take_cover()
    }

    /// Take every picture this player may have drawn, so they can be released.
    pub fn take_pictures(&mut self) -> Vec<Picture> {
        let mut on_screen = self.on_screen.lock();
        let mut pictures: Vec<_> = (on_screen.current.take().map(|f| f.picture))
            .into_iter()
            .chain(on_screen.retired.take())
            .collect();
        drop(on_screen);
        pictures.extend(self.shared.take_cover().map(Picture::Image));
        pictures
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // Aborts a network connection or read that is still blocking.
        self.shared.stop();
        self.send(Command::Stop);
        if let (Some(mixer), Some(audio)) = (&self.mixer, self.shared.audio()) {
            mixer.remove_source(audio);
        }
        self.shared.place().leave();
    }
}

/// The frame on screen, and what moves it on: shared by the player's ticks
/// and what draws its frames off the main thread, where there's that,
/// which moves it on between them as frames come due.
#[derive(Default)]
pub(super) struct OnScreen {
    current: Option<VideoFrame>,
    /// Frames move on as they come due.
    running: bool,
    /// The last seek is a scrub: whatever it has decoded shows.
    scrubbing: bool,
    /// A frame step went on, paused: frames move on to the clock's time
    /// all the same, to the last by then alone (`take_step`).
    stepping: bool,
    /// The frame the last tick left on screen, taken off since, which the
    /// window may have drawn: for the next tick to retire.
    retired: Option<Picture>,
    /// Those taken off after it, between ticks, each when: let go of a
    /// while after (`GONE_FOR`).
    gone: VecDeque<(Picture, Instant)>,
    /// Frames shown between ticks: when, how late, and how many were
    /// passed over for each.
    shown: Vec<(Instant, f64, u32)>,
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
        let Some(mut frames) = shared.frames() else {
            return Moved::default();
        };
        let now = self.running.then(|| match shows_at {
            Some(at) => shared.clock().at(at),
            None => shared.clock().now(),
        });
        let (next, popped) = if self.stepping && !self.running && !stale {
            let ended = shared.video_ended();
            take_step(&mut frames, shared.clock().now(), ended, passed)
        } else {
            let scrub = self.scrubbing.then(|| Scrubbed {
                to: shared.clock().now(),
                shown: self.current.as_ref().map(|f| f.pts),
            });
            take(&mut frames, scrub, stale, now, passed)
        };
        let queued = Some(frames.len());
        drop(frames);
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

/// Take from `frames` the one to show: the latest while scrubbing, a
/// keyframe on its way (`VideoFrame::lead`) only where it's nearer where
/// the `scrub` goes than the frame shown; the first if what's shown is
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
        // A scrub queues only what is to be seen: the latest. Not its
        // keyframe where the frame shown is nearer: a move back a little
        // would show another shot, seconds back; the frame of the scrub
        // before, carried over, if that's there.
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

/// What the telemetry window, and tests, ask of a player.
#[cfg(any(test, debug_assertions))]
impl Player {
    /// The frame cache it keeps frames in, once it's joined it.
    pub(crate) fn frame_cache(&self) -> Option<Arc<frame_cache::FrameCache>> {
        self.shared.cache()
    }

    /// What it decodes besides playing: whether its prefetching runs and
    /// decodes now, and whether its previews' thread runs and holds a
    /// decoder; none for one not started.
    #[cfg(debug_assertions)]
    pub fn background(&self) -> (Option<bool>, Option<(bool, bool)>) {
        (
            self.prefetch.as_ref().map(Prefetch::is_busy),
            self.preview.as_ref().map(Preview::activity),
        )
    }

    /// Whether, paused where its file ends within the frames its decoder
    /// queues, it has kept all it keeps there, for a test: its decoder has
    /// queued every frame to the end, each kept as it's queued, and its
    /// prefetching has done all there is around its playhead now. Neither
    /// keeps another till it seeks or plays.
    #[cfg(all(test, debug_assertions))]
    pub(crate) fn kept_all_to_the_end(&self) -> bool {
        let around = self.around();
        self.shared.eof()
            && around.is_some()
            && (self.prefetch.as_ref())
                .is_some_and(|prefetch| prefetch.wanted() == around && prefetch.is_idle())
    }
}

/// What benchmarks ask of a player.
#[cfg(all(test, target_os = "macos"))]
impl Player {
    /// Whether it filled its frame cache around where it's paused, as
    /// far as it fills it.
    pub(crate) fn prefetched(&self) -> bool {
        (self.prefetch.as_ref())
            .is_some_and(|prefetch| prefetch.wanted().is_some() && prefetch.is_idle())
    }

    /// How many frames it showed following another player of its file,
    /// for benchmarks.
    #[cfg(test)]
    pub(crate) fn followed(&self) -> u64 {
        self.shared.followed()
    }

    /// Whether its frame cache keeps the frame at `time` of its video.
    pub(crate) fn caches(&self, time: f64) -> bool {
        let pick = self.shared.pick(TrackKind::Video);
        (self.shared.cache()).is_some_and(|cache| cache.peek(pick, time).is_some())
    }
}

/// The frame cache previews look in first: the file's. They keep their
/// pictures while the player's open.
fn previews_from(shared: &Shared) -> Option<Arc<frame_cache::Place>> {
    #[cfg(test)]
    if !crate::media::decoder::preview::hooks::from_cache() {
        return None;
    }
    Some(shared.place().clone())
}

#[cfg(test)]
#[path = "tests/player.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/player_properties.rs"]
mod properties;

#[cfg(test)]
#[path = "tests/player_samples.rs"]
mod samples;
