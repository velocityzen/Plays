//! The connection between a block and the device that it casts to.
//!
//! A call to a device can wait for the network. A link therefore runs the
//! session of the device in a separate task, on its own thread. The block
//! sends commands to the task, and reads what the device reported last. Until
//! the device has carried out a command, the link shows the state that the
//! block asked for.
//!
//! The task carries out each command when it arrives. It also asks the device
//! for its state regularly. In a test, the task runs on the background
//! executor of gpui, and uses the time of the test.
//!
//! As a link ends, it stops its device, which stops whatever plays there by
//! then. The next link to the same device therefore waits until the links
//! before it have ended ([`Ends`]).

use std::net::SocketAddr;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use filters::{Deband, Deblock, Filters};
use futures::StreamExt as _;
use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use futures::channel::oneshot;
use futures::future::{Either, select};
use gpui::{BackgroundExecutor, Task};
use parking_lot::Mutex;
use stream_server::{
    Adjustments, Cast, CastRequest, Container, Delivery, Hdr, Pick, Profile, Server, Source,
    SubtitleSource, TextDrawing, VideoInfo, VideoPlan,
};

use super::target::{
    Cover, Device, Error, FOLLOW_POLL, Load, Played, PlayedSubtitles, Session, State, Status,
    Subtitles, Target,
};
use crate::hooks::{Unhooked, changed};
use crate::resources::Resources;
use crate::settings::SubtitleStyle;
use crate::time::Seconds;
use media::framing;
use media::hdr::ToneMapping;
use media::loudness::Measured;
use media::tempo::{MAX_SPEED, MIN_SPEED};
use media::text_encoding;
use media::{Effects, Tags};

/// How often the device is asked what it's doing.
pub(super) const STATUS_POLL: Duration = Duration::from_millis(500);

/// How far behind where it's shown a device playing on can say it is, and
/// be taken to be late in saying so: it says where it was as it was asked,
/// some while before its answer came. Further behind, it fell behind. A
/// device can take 2 s to answer, and the answer some more to come.
const LATE: Duration = Duration::from_millis(2500);

/// The furthest a device is taken to be in its media, or to say it lasts,
/// in seconds: a hundred years, past a live stream's time since 1970.
const LONGEST: f64 = 100.0 * 365.25 * 24.0 * 60.0 * 60.0;

/// What to cast, and how to play it.
#[derive(Clone, Debug)]
pub struct Request {
    pub source: Source,
    /// The title, the artist and the album that a device shows. The title is
    /// the name of the file if the file has no title.
    pub tags: Tags,
    /// The cover art that a device shows, as a JPEG or a PNG.
    pub cover: Option<Arc<[u8]>>,
    pub video: Pick,
    pub audio: Pick,
    pub subtitles: Option<SubtitleChoice>,
    /// The position where playback starts, in seconds.
    pub start: f64,
    pub autoplay: bool,
    pub volume: f32,
    pub muted: bool,
    pub looping: bool,
    /// The playback speed, where 1 is the normal speed.
    ///
    /// It works only on a device that plays the media itself. Other devices
    /// play at normal speed.
    pub speed: f64,
    /// Whether only the sound is cast. The picture then plays here and follows
    /// the device.
    pub picture_here: bool,
    /// The changes to the media.
    pub changes: Changes,
    /// The id of the block that casts.
    ///
    /// It stays the same for all files that the block plays. Another Plays
    /// uses it to play them all in the same place.
    pub cast_id: String,
    /// The decoders and the encoders that the cast shares with playback and
    /// with other casts.
    pub resources: Resources,
}

/// The changes that a block makes to its media, such as delays and picture
/// adjustments.
///
/// A cast includes each change that the device or the stream server can make.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Changes {
    /// The delay of the sound after the picture, in seconds. If it is
    /// negative, the sound plays before the picture.
    pub audio_delay: f64,
    /// The delay of the subtitles, in seconds. If it is negative, they show
    /// earlier.
    ///
    /// The delay applies after [`subtitle_speed`](Self::subtitle_speed).
    pub subtitle_delay: f64,
    /// The factor for the times of the subtitles, where 1 leaves them
    /// unchanged.
    pub subtitle_speed: f64,
    /// The changes to the picture that the stream server makes, if the video
    /// can be re-encoded.
    pub adjustments: Option<Adjustments>,
    /// The changes to the picture that the user made, after the rotation in
    /// the file itself.
    ///
    /// These are for another Plays, which gets the media as it is and changes
    /// the picture itself.
    pub picture: framing::Adjustments,
    /// How HDR video is converted to SDR, if the video is re-encoded as SDR.
    ///
    /// This can use the tone curves in the video: Dolby Vision has one for
    /// each shot, and HDR10+ has one for each scene. Otherwise it uses a curve
    /// of Plays.
    pub tone: ToneMapping,
    /// The filters for the video frames, which deinterlace, deblock and deband.
    /// They run only if the video is re-encoded for another reason.
    pub filters: Filters,
    /// The sound effects that are on. The stream server cannot skip silence.
    pub effects: Effects,
    /// The loudness of the audio track that is cast, if it is known, for the
    /// effect that plays every file at the same loudness.
    pub loudness: Option<Measured>,
}

impl Default for Changes {
    /// None.
    fn default() -> Self {
        Self {
            audio_delay: 0.0,
            subtitle_delay: 0.0,
            subtitle_speed: 1.0,
            adjustments: None,
            picture: framing::Adjustments::default(),
            tone: ToneMapping::default(),
            filters: Filters::default(),
            effects: Effects::default(),
            loudness: None,
        }
    }
}

impl Changes {
    /// `request`, asking for these.
    fn asked_in(self, request: CastRequest) -> CastRequest {
        CastRequest {
            audio_delay: self.audio_delay,
            subtitle_delay: self.subtitle_delay,
            subtitle_speed: self.subtitle_speed,
            adjustments: self.adjustments,
            tone: self.tone,
            filters: self.filters,
            effects: self.effects,
            loudness: self.loudness.map(|measured| measured.loudness),
            ..request
        }
    }
}

/// Subtitles to send to the device.
#[derive(Clone, PartialEq, Debug)]
pub struct SubtitleChoice {
    /// The source of the subtitles. The link finds the text encoding of a
    /// subtitle file itself, on its own thread.
    pub source: SubtitleSource,
    pub language: Option<String>,
    pub name: String,
    pub style: SubtitleStyle,
    /// How to draw text subtitles into the video, if they are drawn into it.
    pub text: Option<TextDrawing>,
}

/// The state of a cast.
#[derive(Clone, PartialEq, Debug)]
pub enum Phase {
    Connecting,
    /// The cast plays on the device.
    ///
    /// `serves` describes in words how the media is served, for example "as
    /// is", "repackaged" or "re-encoded to H.264, subtitles drawn in". A
    /// device that plays the media itself makes all changes, so the other
    /// fields are then `true`.
    On {
        serves: String,
        /// Whether the subtitles are drawn into the video.
        draws_subtitles: bool,
        /// Whether the picture has the same adjustments as here.
        adjusts_picture: bool,
        /// Whether the picture is deblocked.
        deblocks: bool,
        /// Whether the picture is debanded.
        debands: bool,
        /// Whether the sound has the same delay as here.
        delays_sound: bool,
        /// Whether the sound has the same effects as here, except that its
        /// pauses can be as long as they are.
        changes_sound: bool,
        /// Whether pauses play faster if they do here.
        skips_silence: bool,
    },
    /// The cast is over, because the device is gone or cannot play the media.
    Over(Error),
}

enum Command {
    Play,
    Pause,
    Seek(Seconds),
    /// Play this many times as fast, where the device plays the media
    /// itself.
    Speed(f64),
    /// Pause, and show the next frame, or the one before where not
    /// `forward`, where the device plays the media itself.
    Step {
        forward: bool,
    },
    Volume {
        volume: f32,
        muted: bool,
    },
    Looping(bool),
    /// Other subtitles; where the video has subtitles drawn in, or is to,
    /// the media is loaded again with them, from `start`.
    Subtitles {
        subtitles: Option<Box<SubtitleChoice>>,
        start: f64,
        autoplay: bool,
    },
    /// Load the media again with other tracks, from `start`.
    Reload {
        video: Pick,
        audio: Pick,
        loudness: Option<Measured>,
        start: f64,
        autoplay: bool,
    },
    /// Other delays or adjustments: where they differ from what the media
    /// was served with, it is served again with them, from `start`.
    Changes {
        changes: Changes,
        start: f64,
        autoplay: bool,
    },
    /// What the device is to go on to by itself once what it plays ends, or
    /// that it isn't to.
    Next(Option<Box<Request>>),
}

impl Command {
    /// Whether it's of the file it was asked for, and nothing to the next.
    fn is_of_its_file(&self) -> bool {
        match self {
            Self::Seek(_)
            | Self::Step { .. }
            | Self::Subtitles { .. }
            | Self::Reload { .. }
            | Self::Changes { .. }
            | Self::Next(_) => true,
            Self::Play | Self::Pause | Self::Speed(_) | Self::Volume { .. } | Self::Looping(_) => {
                false
            }
        }
    }
}

/// A command, and which of the files the device went on to it's for: the
/// first is 0.
type Asking = (u64, Command);

/// What the link's thread tells the block.
struct Shared {
    phase: Phase,
    /// Which of the files it went on to by itself it plays: the first is 0.
    file: u64,
    /// The one it went on to last.
    went_on_to: Option<Source>,
    /// Whether the device can go on to another by itself.
    takes_next: bool,
    /// What the device last said, and when it was there.
    status: Option<(Status, Instant)>,
    /// Playing, it has been seen to move on since it was last told where
    /// to be: until then, it may be getting going, and isn't moved on.
    moving: bool,
    /// How many commands had been done then.
    done: u64,
    /// How long the media is, as the stream server read it.
    duration: Option<f64>,
    /// What last went wrong, for the block to say.
    failure: Option<String>,
    /// Whether the device is to be left as it is once the link goes, as the
    /// block says (`Link::pass_on`).
    passing_on: bool,
}

/// What the block last asked for: where the device should be, and whether
/// it should play.
#[derive(Clone, Copy, Debug)]
struct Asked {
    position: f64,
    playing: bool,
}

/// The links that have not ended yet, for the next link to a device to wait for
/// those that let go of it.
#[derive(Default)]
pub struct Ends(Vec<End>);

/// The end of a link.
struct End {
    device: Device,
    /// The link's, set as it's let go of.
    stop: Arc<AtomicBool>,
    /// Closed as the link's task ends, once it has done all it does to the
    /// device. Nothing is sent.
    ended: oneshot::Receiver<()>,
}

impl Ends {
    /// The ends of the links to `device` that were let go of, for a link that
    /// starts now to wait for. One that still casts is another block's: the
    /// new link takes its place, and the device says so.
    fn due(&mut self, device: &Device) -> Vec<oneshot::Receiver<()>> {
        self.0.retain_mut(|end| end.ended.try_recv() == Ok(None));
        self.0
            .extract_if(.., |end| {
                end.device.is(device) && end.stop.load(Ordering::Relaxed)
            })
            .map(|end| end.ended)
            .collect()
    }
}

/// A cast to one device.
///
/// If you drop the link, the device stops in the background, unless
/// [`pass_on`](Self::pass_on) was called.
pub struct Link {
    device: Device,
    commands: UnboundedSender<Asking>,
    /// Set as the link goes, so the media isn't read on for it.
    stop: Arc<AtomicBool>,
    shared: Arc<Mutex<Shared>>,
    /// Commands sent so far.
    sent: u64,
    asked: Asked,
    /// Which of the files the device went on to by itself the block knows
    /// it plays (`take_went_on`).
    file: u64,
    /// Whose time the device is moved on by, since it was heard: in a
    /// test, the time the test moves on.
    executor: BackgroundExecutor,
    /// The link's task, which stops the device once the link goes.
    task: Option<Task<()>>,
}

impl Link {
    /// Starts a cast, and returns at once.
    ///
    /// A task on `executor` connects to `device`, lets `server` serve the
    /// media, and loads it on the device. Read [`phase`](Self::phase) to find
    /// out whether this succeeded.
    ///
    /// The task first waits for the links in `ends` that were dropped or
    /// stopped but still have to stop `device`. `ends` then has this link too.
    pub fn start(
        target: Arc<dyn Target>,
        device: Device,
        server: Server,
        request: Request,
        ends: &mut Ends,
        executor: &BackgroundExecutor,
    ) -> Self {
        let (commands, receiver) = mpsc::unbounded();
        let shared = Arc::new(Mutex::new(Shared {
            phase: Phase::Connecting,
            file: 0,
            went_on_to: None,
            takes_next: false,
            status: None,
            moving: false,
            done: 0,
            duration: None,
            failure: None,
            passing_on: false,
        }));
        let asked = Asked {
            position: request.start,
            playing: request.autoplay,
        };
        let stop = Arc::new(AtomicBool::new(false));
        let before = ends.due(&device);
        let (ending, ended) = oneshot::channel::<()>();
        ends.0.push(End {
            device: device.clone(),
            stop: Arc::clone(&stop),
            ended,
        });
        let spawned = {
            let device = device.clone();
            let shared = Arc::clone(&shared);
            let served = (server, Arc::clone(&stop));
            let name = decoders::thread_name("cast to", &device.name);
            let looping = executor.clone();
            Hooked::apart(name, executor, async move {
                // Dropped as the task ends, however it does.
                let _ending = ending;
                for end in before {
                    let _ = end.await;
                }
                let link = (&*target, &device, served);
                run(link, request, receiver, shared, &looping).await;
            })
        };
        let task = spawned
            .inspect_err(|err| {
                shared.lock().phase = Phase::Over(Error::Failed(err.to_string()));
            })
            .ok();
        Self {
            device,
            commands,
            stop,
            shared,
            sent: 0,
            asked,
            file: 0,
            executor: executor.clone(),
            task,
        }
    }

    /// Ends the cast, and returns the task that stops the device, so that the
    /// caller can wait for it.
    ///
    /// Returns `None` if the task of the link did not start.
    pub fn stop(mut self) -> Option<Task<()>> {
        self.task.take()
    }

    /// Keeps the state of the device when the link ends, so that the block can
    /// cast its next file there.
    ///
    /// Another Plays then plays the next file in the same place. All other
    /// devices stop.
    pub fn pass_on(&self) {
        self.shared.lock().passing_on = true;
    }

    /// Returns the device.
    pub fn device(&self) -> &Device {
        &self.device
    }

    /// Returns the current state of the cast.
    pub fn phase(&self) -> Phase {
        self.shared.lock().phase.clone()
    }

    /// Returns the last problem as text for the user, and clears it.
    pub fn take_failure(&self) -> Option<String> {
        self.shared.lock().failure.take()
    }

    /// Where the device is, and whether it plays: what it last said, moved
    /// on by the time since once it's seen moving; or what was last asked
    /// of it, until it has done that. Loading, it plays where it was asked
    /// to, once it can: a TV loading what it was given paused, or never
    /// ready to play it, doesn't play.
    fn shown(&self) -> (f64, bool) {
        let shared = self.shared.lock();
        match shared.status {
            Some((status, at)) if shared.done >= self.sent => {
                let mut position = status.position.0;
                if status.state == State::Playing && shared.moving {
                    let since = now(&self.executor).saturating_duration_since(at);
                    position += since.as_secs_f64() * status.speed;
                }
                if let Some(duration) = status.duration.map(|d| d.0).or(shared.duration) {
                    position = position.min(duration);
                }
                let playing = match status.state {
                    State::Playing => true,
                    State::Buffering => self.asked.playing,
                    State::Paused | State::Ended => false,
                };
                (position.max(0.0), playing)
            }
            _ => (self.asked.position, self.asked.playing),
        }
    }

    /// Returns the current position in seconds.
    ///
    /// It is calculated from the last report of the device. While a command is
    /// in progress, it is the position that the command asks for.
    pub fn position(&self) -> f64 {
        self.shown().0
    }

    /// Returns `true` if the device plays, or will play when it has loaded the
    /// media.
    pub fn is_playing(&self) -> bool {
        self.shown().1
    }

    /// Returns `true` if the device plays, and its position has changed since
    /// the last command that moved it.
    ///
    /// A picture that plays here follows the device only then. Before that, it
    /// waits.
    pub fn is_moving(&self) -> bool {
        let shared = self.shared.lock();
        shared.done >= self.sent
            && shared.moving
            && shared
                .status
                .is_some_and(|(status, _)| status.state == State::Playing)
    }

    /// Returns the position up to which the device has loaded the media, in
    /// seconds.
    ///
    /// Returns `None` if the device does not report it. It is also `None`
    /// after a jump out of the loaded range, until the next report.
    pub fn loaded(&self) -> Option<f64> {
        let position = self.position();
        let (status, _) = self.shared.lock().status?;
        let loaded = status.loaded?.0;
        (status.position.0..loaded)
            .contains(&position)
            .then_some(loaded)
    }

    /// Returns `true` if the media played to its end.
    pub fn has_ended(&self) -> bool {
        let shared = self.shared.lock();
        shared.done >= self.sent
            && shared
                .status
                .is_some_and(|(status, _)| status.state == State::Ended)
    }

    /// Returns the duration in seconds, or `None` if it is not known or the
    /// media has no end.
    pub fn duration(&self) -> Option<f64> {
        let shared = self.shared.lock();
        shared
            .status
            .and_then(|(status, _)| status.duration.map(|d| d.0))
            .or(shared.duration)
    }

    fn send(&mut self, command: Command, asked: Asked) {
        self.asked = asked;
        self.sent += 1;
        let _ = self.commands.unbounded_send((self.file, command));
    }

    /// Returns `true` if the device can continue with another file by itself.
    /// See [`set_next`](Self::set_next).
    pub fn takes_next(&self) -> bool {
        self.shared.lock().takes_next
    }

    /// Sets the file that the device starts by itself when the current file
    /// ends.
    ///
    /// `None` removes the file that was set before. The current playback does
    /// not change. Call [`take_went_on`](Self::take_went_on) to find out when
    /// the device has started the file.
    pub fn set_next(&self, next: Option<Request>) {
        let next = Command::Next(next.map(Box::new));
        let _ = self.commands.unbounded_send((self.file, next));
    }

    /// Returns the file that the device started by itself, once for each file.
    ///
    /// From then on, the state and the commands of the link are about that
    /// file.
    pub fn take_went_on(&mut self) -> Option<Source> {
        let shared = self.shared.lock();
        let before = std::mem::replace(&mut self.file, shared.file);
        (before != shared.file).then(|| shared.went_on_to.clone())?
    }

    /// Starts or resumes playback. If the media played to its end, it starts
    /// again from the beginning.
    pub fn play(&mut self) {
        let position = if self.has_ended() {
            0.0
        } else {
            self.position()
        };
        self.send(
            Command::Play,
            Asked {
                position,
                playing: true,
            },
        );
    }

    /// Pauses playback.
    pub fn pause(&mut self) {
        let position = self.position();
        self.send(
            Command::Pause,
            Asked {
                position,
                playing: false,
            },
        );
    }

    /// Moves playback to a position, which is limited to the duration of the
    /// media.
    pub fn seek(&mut self, Seconds(time): Seconds) {
        let time = match self.duration() {
            Some(duration) => time.clamp(0.0, duration),
            None => time.max(0.0),
        };
        let playing = self.is_playing();
        self.send(
            Command::Seek(Seconds(time)),
            Asked {
                position: time,
                playing,
            },
        );
    }

    /// Sets the volume, from 0 to [`media::MAX_VOLUME`], and whether the sound
    /// is muted.
    pub fn set_volume(&mut self, volume: f32, muted: bool) {
        let (position, playing) = self.shown();
        self.send(
            Command::Volume { volume, muted },
            Asked { position, playing },
        );
    }

    /// Sets the playback speed, where 1 is the normal speed. Only a device
    /// that plays the media itself supports this.
    pub fn set_speed(&mut self, speed: f64) {
        let (position, playing) = self.shown();
        self.send(Command::Speed(speed), Asked { position, playing });
    }

    /// Pauses, and shows the next frame, or the previous one if `forward` is
    /// `false`.
    ///
    /// Only a device that plays the media itself supports this. Other devices
    /// ignore it.
    pub fn step(&mut self, forward: bool) {
        let position = self.position();
        self.send(
            Command::Step { forward },
            Asked {
                position,
                playing: false,
            },
        );
    }

    /// Sets whether the media starts again when it ends.
    pub fn set_looping(&mut self, looping: bool) {
        let (position, playing) = self.shown();
        self.send(Command::Looping(looping), Asked { position, playing });
    }

    /// Shows other subtitles, or none.
    ///
    /// The device loads the media again at the current position if this needs
    /// another version of the media. An example is a video with the subtitles
    /// drawn into it.
    pub fn set_subtitles(&mut self, subtitles: Option<SubtitleChoice>) {
        let (position, playing) = self.shown();
        self.send(
            Command::Subtitles {
                subtitles: subtitles.map(Box::new),
                start: position,
                autoplay: playing,
            },
            Asked { position, playing },
        );
    }

    /// Changes the delays and the adjustments of the media.
    ///
    /// If this needs another version of the media, the device loads it at the
    /// current position. A device that plays the media itself makes the
    /// changes without loading it again.
    pub fn set_changes(&mut self, changes: Changes) {
        let (position, playing) = self.shown();
        self.send(
            Command::Changes {
                changes,
                start: position,
                autoplay: playing,
            },
            Asked { position, playing },
        );
    }

    /// Plays other video or audio streams.
    ///
    /// The device loads the media again at the current position. A device that
    /// plays the media itself changes the streams without loading it again.
    /// `loudness` is that of the new audio stream, if it is known.
    pub fn reload(&mut self, video: Pick, audio: Pick, loudness: Option<Measured>) {
        let (position, playing) = self.shown();
        self.send(
            Command::Reload {
                video,
                audio,
                loudness,
                start: position,
                autoplay: playing,
            },
            Asked { position, playing },
        );
    }
}

impl Drop for Link {
    /// Its task goes on to stop the device, as the commands end.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(task) = self.task.take() {
            task.detach();
        }
    }
}

/// The hooks a link calls: none, but in a test.
#[cfg(not(test))]
type Hooked = Unhooked;
#[cfg(test)]
use hooks::Hooked;

impl Hooks for Unhooked {}

/// What a link asks of a test: where it runs, the time it goes by, and
/// when a device heard where it was on that time.
trait Hooks {
    /// Run `link` apart from the windows, handing back a task that ends
    /// with it: on a thread of its own called `name`, as each call to a
    /// device may wait seconds on the network, and the executor's threads
    /// are few and shared by all the app's background work.
    fn apart(
        name: String,
        executor: &BackgroundExecutor,
        link: impl Future<Output = ()> + Send + 'static,
    ) -> std::io::Result<Task<()>> {
        let (done, ended) = oneshot::channel::<()>();
        std::thread::Builder::new().name(name).spawn(move || {
            // Dropped as the thread ends, however it does.
            let _done = done;
            futures::executor::block_on(link);
        })?;
        Ok(executor.spawn(async move {
            let _ = ended.await;
        }))
    }

    /// The time now, by `executor`'s clock: the system's, read as it is.
    fn now(_executor: &BackgroundExecutor) -> Instant {
        Instant::now()
    }

    /// `at`, when the device heard where it was by the system's time, on
    /// the time the link goes by, which is `now`: `at`, as it's the
    /// system's.
    fn heard_at(&mut self, at: Instant, _now: Instant) -> Instant {
        at
    }
}

/// Cast to a device of a target, served from a server given up on as its
/// flag is set (`link`): do what the block asks as it asks, and else a
/// round each poll of `executor`'s time, until the block lets go, which
/// stops the device unless the block passes it on (`Link::pass_on`), or the
/// device goes away.
async fn run(
    (target, device, served): (&dyn Target, &Device, (Server, Arc<AtomicBool>)),
    request: Request,
    mut commands: UnboundedReceiver<Asking>,
    shared: Arc<Mutex<Shared>>,
    executor: &BackgroundExecutor,
) {
    let started =
        Worker::start(target, device, served, request, Arc::clone(&shared)).inspect_err(|err| {
            log::warn!("can't cast to {}: {err}", device.name);
            shared.lock().phase = Phase::Over(err.clone());
        });
    changed();
    let Ok(mut worker) = started else {
        return;
    };
    loop {
        let poll = executor.timer(worker.poll());
        let mut batch = Vec::new();
        match select(commands.next(), pin!(poll)).await {
            Either::Left((Some(command), _)) => batch.push(command),
            Either::Left((None, _)) if shared.lock().passing_on => {
                return worker.pass_on();
            }
            Either::Left((None, _)) => return worker.stop(),
            Either::Right(_) => {}
        }
        // Those sent meanwhile too.
        while let Ok(command) = commands.try_recv() {
            batch.push(command);
        }
        let round = worker.serve_once(batch, || now(executor));
        changed();
        if round == Round::Over {
            return;
        }
    }
}

/// What a device says, `heard` at the time with it, against what it said
/// `before`, where it was seen playing on both times: where it was shown
/// moving on from before, if it's now behind that by no more than `LATE`,
/// as late in saying so; else what it says now.
fn late_or_not(before: Option<(Status, Instant)>, heard: (Status, Instant)) -> (Status, Instant) {
    let (status, at) = heard;
    let Some((was, was_at)) = before else {
        return heard;
    };
    let shown = was.position.0 + at.saturating_duration_since(was_at).as_secs_f64() * was.speed;
    let behind = shown - status.position.0;
    if behind > 0.0 && behind <= LATE.as_secs_f64() * was.speed {
        let status = Status {
            position: was.position,
            ..status
        };
        return (status, was_at);
    }
    heard
}

/// The time now, by `executor`'s clock: in a test, the time the test moves
/// on; in the app, the system's, read as it is.
fn now(executor: &BackgroundExecutor) -> Instant {
    Hooked::now(executor)
}

/// Whether a round leaves the cast going.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Round {
    Going,
    /// The device went away, or plays something else now.
    Over,
}

/// A file as it's served for the device.
struct Item {
    request: CastRequest,
    cast: Cast,
    /// Its cover art, served beside each cast of it.
    cover: Option<Arc<[u8]>>,
    subtitles: Option<SubtitleChoice>,
    load: Load,
}

impl Item {
    /// `request`, served by `server` for the device at `address`, whose
    /// `session` plays as `profile` says; unless `stop` is set
    /// meanwhile.
    fn serve(
        session: &dyn Session,
        profile: &Profile,
        (server, stop): (&mut Server, &Arc<AtomicBool>),
        address: SocketAddr,
        request: Request,
    ) -> Result<Self, Error> {
        // A player reads a file's subtitles itself.
        let subtitles = match profile.is_player {
            true => request.subtitles,
            false => request.subtitles.map(with_encoding),
        };
        let cast_request = request.changes.asked_in(CastRequest {
            subtitles: subtitles.as_ref().map(|choice| choice.source.clone()),
            text: subtitles.as_ref().and_then(|choice| choice.text.clone()),
            video: request.video,
            audio: request.audio,
            // Casting shares decoders and room on the GPU with playback.
            decoders: Some(request.resources.media.decoders),
            encoders: request.resources.encoders,
            ..CastRequest::new(request.source, profile.clone())
        });
        let cast = server
            .add_cancellable(cast_request.clone(), address, stop)
            .map_err(|err| Error::Failed(err.to_string()))?;
        let load = Load {
            tags: request.tags,
            start: request.start,
            autoplay: request.autoplay,
            volume: request.volume,
            muted: request.muted,
            picture_here: request.picture_here,
            cast_id: request.cast_id,
            cover: cover(session, server, &cast, request.cover.as_deref()),
            ..load_for(&cast)
        };
        let mut item = Self {
            request: cast_request,
            cast,
            cover: request.cover,
            subtitles,
            load,
        };
        if !profile.is_player {
            item.load.subtitles = item.served_subtitles();
        }
        Ok(item)
    }

    /// The subtitles picked, at the stream server's URLs for them.
    fn served_subtitles(&self) -> Option<Subtitles> {
        let choice = self.subtitles.as_ref()?;
        Some(Subtitles {
            source: choice.source.clone(),
            webvtt_url: self.cast.webvtt_url()?,
            srt_url: self.cast.srt_url()?,
            language: choice.language.clone(),
            name: choice.name.clone(),
            style: choice.style.clone(),
        })
    }
}

/// The session, on the link's thread, and what it plays.
struct Worker {
    session: Box<dyn Session>,
    /// What it plays, as it said once connected.
    profile: Profile,
    server: Server,
    /// Set as the link goes: the media isn't read on for it.
    stop: Arc<AtomicBool>,
    address: SocketAddr,
    /// What the device plays, and what it's to go on to by itself.
    item: Item,
    next: Option<Item>,
    /// How many times it went on.
    file: u64,
    looping: bool,
    /// What the device last said it was doing.
    state: State,
    /// Where it was first heard playing since it was last told where to
    /// be: it's moving once it's somewhere else.
    since: Option<Seconds>,
    /// Commands done so far.
    done: u64,
    /// What it tells a test, and asks of it: in one, when the device last
    /// said it heard where it was, on the test's time.
    hooks: Hooked,
    shared: Arc<Mutex<Shared>>,
}

impl Worker {
    fn start(
        target: &dyn Target,
        device: &Device,
        served: (Server, Arc<AtomicBool>),
        request: Request,
        shared: Arc<Mutex<Shared>>,
    ) -> Result<Self, Error> {
        Self::made(target, device, served, request, shared)?.begin(device)
    }

    /// Connected to `device`, its cast served, and not yet told to play
    /// it.
    fn made(
        target: &dyn Target,
        device: &Device,
        (mut server, stop): (Server, Arc<AtomicBool>),
        request: Request,
        shared: Arc<Mutex<Shared>>,
    ) -> Result<Self, Error> {
        let session = target.connect(device)?;
        let profile = session.profile();
        let (video, audio) = (request.video, request.audio);
        let (changes, speed) = (request.changes, request.speed);
        let looping = request.looping;
        let served = (&mut server, &stop);
        let item = Item::serve(&*session, &profile, served, device.address, request)?;
        let mut worker = Self {
            session,
            profile,
            server,
            stop,
            address: device.address,
            item,
            next: None,
            file: 0,
            looping,
            state: State::Buffering,
            since: None,
            done: 0,
            hooks: Hooked::default(),
            shared,
        };
        if worker.profile.is_player {
            worker.item.load.played = Some(Box::new(Played {
                video,
                audio,
                subtitles: worker.played_subtitles(),
                changes,
                speed,
            }));
        }
        Ok(worker)
    }

    /// Have the device play the cast, unless the link was let go of while
    /// it was made, which takes a while: it isn't served then.
    fn begin(mut self, device: &Device) -> Result<Self, Error> {
        if self.stop.load(Ordering::Relaxed) {
            self.server.remove(&self.item.cast);
            return Err(Error::Failed("called off before it played".into()));
        }
        if let Err(err) = self.session.load(&self.item.load) {
            self.server.remove(&self.item.cast);
            let _ = self.session.stop();
            return Err(err);
        }
        {
            let mut shared = self.shared.lock();
            shared.phase = on(&self.item.cast, &self.profile);
            shared.duration = self.item.cast.duration();
        }
        log::info!(
            "casting to {} ({}): {}",
            device.name,
            device.kind,
            served(&self.item.cast, &self.profile)
        );
        Ok(self)
    }

    /// How often the device is asked what it's doing: as often as a
    /// picture here follows it.
    fn poll(&self) -> Duration {
        if self.item.load.picture_here {
            FOLLOW_POLL
        } else {
            STATUS_POLL
        }
    }

    /// A round: do `commands`, what the block asked since the last, and ask
    /// the device what it's doing, heard as it answers, by `now`, where it
    /// doesn't say when.
    fn serve_once(&mut self, commands: Vec<Asking>, now: impl Fn() -> Instant) -> Round {
        self.done += (commands.iter())
            .filter(|(_, command)| !matches!(command, Command::Next(_)))
            .count() as u64;
        let file = self.file;
        // What was asked of a file it has gone on from is nothing to this.
        let commands = (commands.into_iter())
            .filter(|(of, command)| *of == file || !command.is_of_its_file())
            .map(|(_, command)| command)
            .collect();
        for command in coalesce(commands) {
            self.follow();
            if self.file != file && command.is_of_its_file() {
                continue;
            }
            if matches!(
                command,
                Command::Play
                    | Command::Seek(_)
                    | Command::Step { .. }
                    | Command::Subtitles { .. }
                    | Command::Reload { .. }
            ) {
                self.since = None;
            }
            let applied = match self.apply(command) {
                Err(Error::FileRefused { from, playing }) => self.as_made(from, playing),
                applied => applied,
            };
            match applied {
                Ok(()) => {}
                Err(Error::Failed(why)) => {
                    log::warn!("casting: {why}");
                    self.shared.lock().failure = Some(why);
                }
                Err(over) => return self.over(over),
            }
        }
        let mut status = self.session.status();
        if self.follow() {
            // It may have been of the file before.
            status = self.session.status();
        }
        let status = match status {
            Ok(status) => in_reason(status),
            Err(Error::FileRefused { from, playing }) => {
                self.since = None;
                return match self.as_made(from, playing) {
                    Ok(()) => Round::Going,
                    Err(over) => self.over(over),
                };
            }
            Err(Error::Failed(why)) => {
                log::debug!("casting: no status: {why}");
                return Round::Going;
            }
            Err(over) => return self.over(over),
        };
        // Not as the round began: an answer may take a while to come.
        let heard = now();
        self.state = status.state;
        if status.state == State::Ended && self.looping && !self.item.load.live {
            self.since = None;
            match self.restart() {
                Err(Error::Failed(why)) => log::debug!("casting: looping: {why}"),
                Err(over) => return self.over(over),
                Ok(()) => {}
            }
            return Round::Going;
        }
        let moving = status.state == State::Playing
            && *self.since.get_or_insert(status.position) != status.position;
        if status.state != State::Playing {
            self.since = None;
        }
        let at = status.at.map_or(heard, |at| self.hooks.heard_at(at, heard));
        let mut shared = self.shared.lock();
        if shared.file != self.file {
            shared.file = self.file;
            shared.went_on_to = Some(self.item.request.source.clone());
            shared.phase = on(&self.item.cast, &self.profile);
            shared.duration = self.item.cast.duration();
            shared.moving = false;
        }
        shared.takes_next = self.session.takes_next();
        let before = shared.status.filter(|_| shared.moving && moving);
        shared.status = Some(late_or_not(before, (status, at)));
        shared.moving = moving;
        shared.done = self.done;
        Round::Going
    }

    /// Take what was next for what the device plays, if it went on to that
    /// by itself: whether it did.
    fn follow(&mut self) -> bool {
        if !self.session.take_went_on() {
            return false;
        }
        let Some(mut next) = self.next.take() else {
            return false;
        };
        log::info!("casting: it went on to {}", next.load.url);
        next.load.volume = self.item.load.volume;
        next.load.muted = self.item.load.muted;
        let before = std::mem::replace(&mut self.item, next);
        self.server.remove(&before.cast);
        self.file += 1;
        self.state = State::Buffering;
        self.since = None;
        true
    }

    /// Have the device go on to `next` once what it plays ends, or to
    /// nothing. It plays on where that can't be done, which isn't said: the
    /// block has it play what's next then.
    fn serve_next(&mut self, next: Option<Request>) -> Result<(), Error> {
        // As it says now: not as for one it refused.
        let profile = self.session.profile();
        let next = next
            .filter(|_| self.session.takes_next())
            .map(|next| {
                let served = (&mut self.server, &self.stop);
                Item::serve(&*self.session, &profile, served, self.address, next)
            })
            .transpose()
            .inspect_err(|err| log::info!("casting: can't serve what's next: {err}"))
            .ok()
            .flatten();
        let told = self.session.set_next(next.as_ref().map(|next| &next.load));
        // The device leaves the URL of the one before once it's told.
        if let Some(before) = std::mem::replace(&mut self.next, next) {
            self.server.remove(&before.cast);
        }
        match told {
            Err(Error::Failed(why)) => {
                log::info!("casting: what's next: {why}");
                Ok(())
            }
            told => told,
        }
    }

    fn apply(&mut self, command: Command) -> Result<(), Error> {
        match command {
            Command::Next(next) => self.serve_next(next.map(|next| *next)),
            // A device that plays the media itself is told of other tracks,
            // subtitles and changes, and nothing is served again.
            Command::Subtitles { subtitles, .. } if self.profile.is_player => {
                self.item.subtitles = subtitles.map(|choice| *choice);
                self.item.request.subtitles = self
                    .item
                    .subtitles
                    .as_ref()
                    .map(|choice| choice.source.clone());
                let subtitles = self.played_subtitles();
                self.tell_played(|played| played.subtitles = subtitles)
            }
            Command::Reload {
                video,
                audio,
                loudness,
                ..
            } if self.profile.is_player => {
                self.item.request.video = video;
                self.item.request.audio = audio;
                self.tell_played(|played| {
                    played.video = video;
                    played.audio = audio;
                    played.changes.loudness = loudness;
                })
            }
            Command::Changes { changes, .. } if self.profile.is_player => {
                self.item.request = changes.asked_in(self.item.request.clone());
                self.tell_played(|played| played.changes = changes)
            }
            Command::Speed(speed) if self.profile.is_player => {
                self.tell_played(|played| played.speed = speed)
            }
            Command::Step { forward } if self.profile.is_player => {
                self.session.step(forward)?;
                self.state = State::Paused;
                Ok(())
            }
            // Other devices play at their own speed, and can't step.
            Command::Speed(_) | Command::Step { .. } => Ok(()),
            Command::Play if self.state == State::Ended => self.restart(),
            Command::Play => self.session.play(),
            Command::Pause => self.session.pause(),
            Command::Seek(time) => {
                self.session.seek(time)?;
                // Sent back from the end, it plays from there, even before
                // the device next says where it is.
                if self.state == State::Ended {
                    self.state = State::Paused;
                }
                Ok(())
            }
            Command::Volume { volume, muted } => {
                self.item.load.volume = volume;
                self.item.load.muted = muted;
                self.session.set_volume(volume, muted)
            }
            Command::Looping(looping) => {
                self.looping = looping;
                Ok(())
            }
            Command::Subtitles {
                subtitles,
                start,
                autoplay,
            } => self.serve_subtitles(
                subtitles.map(|choice| with_encoding(*choice)),
                start,
                autoplay,
            ),
            Command::Reload {
                video,
                audio,
                loudness,
                start,
                autoplay,
            } => {
                let request = CastRequest {
                    video,
                    audio,
                    loudness: loudness.map(|measured| measured.loudness),
                    ..self.item.request.clone()
                };
                self.serve_again(request, self.item.subtitles.clone(), start, autoplay)
            }
            Command::Changes {
                changes,
                start,
                autoplay,
            } => {
                let request = changes.asked_in(self.item.request.clone());
                if self.serves_as(&request) {
                    // As it can't be delayed or adjusted, or already is.
                    self.item.request = request;
                    return Ok(());
                }
                self.since = None;
                self.serve_again(request, self.item.subtitles.clone(), start, autoplay)
            }
        }
    }

    /// Have the device play the media as `change` makes what it was told
    /// to, unless that's as it was.
    fn tell_played(&mut self, change: impl FnOnce(&mut Played)) -> Result<(), Error> {
        let Some(played) = &mut self.item.load.played else {
            return Ok(());
        };
        let was = played.clone();
        change(played);
        if *played == was {
            return Ok(());
        }
        self.session.set_played(played)
    }

    /// The subtitles picked, as a device that plays the media itself shows
    /// them: a file's served beside the media, as it is. None where it
    /// can't be served.
    fn played_subtitles(&mut self) -> Option<PlayedSubtitles> {
        let choice = self.item.subtitles.as_ref()?;
        let cast = &self.item.cast;
        let certificate = |url: &str| cast.certificate_of(url).map(str::to_owned);
        let mut beside = |path: &std::path::Path| {
            self.server
                .add_beside(cast, path)
                .inspect_err(|err| {
                    log::warn!("casting: can't serve {}: {err}", path.display());
                    self.shared.lock().failure = Some(format!("can't serve the subtitles: {err}"));
                })
                .ok()
                .map(|url| (certificate(&url), url))
        };
        Some(match &choice.source {
            SubtitleSource::Track(index) => PlayedSubtitles::Stream {
                index: *index,
                forced: false,
            },
            SubtitleSource::Forced(index) => PlayedSubtitles::Stream {
                index: *index,
                forced: true,
            },
            SubtitleSource::Captions(video, kind) => PlayedSubtitles::Captions {
                video: *video,
                kind: *kind,
            },
            SubtitleSource::File {
                path,
                stream,
                class,
                ..
            } => {
                let (certificate, url) = beside(path)?;
                PlayedSubtitles::File {
                    url,
                    certificate,
                    stream: *stream,
                    forced: false,
                    class: class.clone(),
                }
            }
            SubtitleSource::Bitmaps {
                path,
                stream,
                forced,
            } => {
                let (certificate, url) = beside(path)?;
                PlayedSubtitles::File {
                    url,
                    certificate,
                    stream: *stream,
                    forced: *forced,
                    class: None,
                }
            }
        })
    }

    /// Serve `subtitles` from now on: in the playlist beside the media,
    /// or, where they go in the picture, with the media served again, to
    /// play from `start`, `autoplay` or not.
    fn serve_subtitles(
        &mut self,
        subtitles: Option<SubtitleChoice>,
        start: f64,
        autoplay: bool,
    ) -> Result<(), Error> {
        let request = CastRequest {
            subtitles: subtitles.as_ref().map(|choice| choice.source.clone()),
            text: subtitles.as_ref().and_then(|choice| choice.text.clone()),
            ..self.item.request.clone()
        };
        let planned = self.item.cast.plan_for(&request);
        let drawn = planned.as_ref().and_then(|plan| plan.subtitles.clone());
        let redrawn = drawn.is_some() && request.text != self.item.request.text;
        // A file as it is goes as HLS while its subtitles go in the
        // playlist alone, and back once they're off.
        let moved = planned.is_some_and(|plan| plan.delivery != self.item.cast.plan().delivery);
        if drawn != self.item.cast.plan().subtitles || redrawn || moved {
            // In the picture: served again, at URLs of its own, so
            // nothing made with the old ones is fetched.
            return self.serve_again(request, subtitles, start, autoplay);
        }
        self.server
            .set_subtitles(&mut self.item.cast, request.subtitles.clone())
            .map_err(|err| Error::Failed(format!("can't serve the subtitles: {err}")))?;
        self.item.subtitles = subtitles;
        self.item.request = request;
        self.item.load.subtitles = self.item.served_subtitles();
        self.session
            .set_subtitles(self.item.load.subtitles.as_ref())
    }

    /// Serve the media again as `request` says, with `subtitles`, and
    /// load it there from `start`.
    fn serve_again(
        &mut self,
        request: CastRequest,
        subtitles: Option<SubtitleChoice>,
        start: f64,
        autoplay: bool,
    ) -> Result<(), Error> {
        let cast = self
            .server
            .add_cancellable(request.clone(), self.address, &self.stop)
            .map_err(|err| Error::Failed(err.to_string()))?;
        let old = std::mem::replace(&mut self.item.cast, cast);
        self.item.request = request;
        self.item.subtitles = subtitles;
        self.item.load = Load {
            tags: std::mem::take(&mut self.item.load.tags),
            start,
            autoplay,
            volume: self.item.load.volume,
            muted: self.item.load.muted,
            picture_here: self.item.load.picture_here,
            cast_id: std::mem::take(&mut self.item.load.cast_id),
            cover: cover(
                &*self.session,
                &mut self.server,
                &self.item.cast,
                self.item.cover.as_deref(),
            ),
            ..load_for(&self.item.cast)
        };
        self.item.load.subtitles = self.item.served_subtitles();
        let loaded = self.session.load(&self.item.load);
        // The device leaves the old URL once it has the new one.
        self.server.remove(&old);
        self.shared.lock().phase = on(&self.item.cast, &self.profile);
        loaded
    }

    /// Give the device the media as the stream server makes it for what it
    /// now says it plays, as it couldn't play the file as it is
    /// (`Error::FileRefused`): from `from`, played as `playing` says. It's
    /// stopped where it can't be.
    fn as_made(&mut self, from: f64, playing: bool) -> Result<(), Error> {
        self.profile = self.session.profile();
        let request = CastRequest {
            profile: self.profile.clone(),
            ..self.item.request.clone()
        };
        let given = self.serve_again(request, self.item.subtitles.clone(), from, playing);
        if let Err(err) = &given {
            log::warn!("casting: can't serve it again for what it plays: {err}");
            let _ = self.session.stop();
        }
        given
    }

    /// Whether the media goes as `request` would have it already: its
    /// subtitles delayed and sped as they are, and its sound and picture
    /// as they would be planned.
    fn serves_as(&self, request: &CastRequest) -> bool {
        let served = self.item.cast.plan();
        let asked = self.item.cast.request();
        request.subtitle_delay == asked.subtitle_delay
            && request.subtitle_speed == asked.subtitle_speed
            && self.item.cast.plan_for(request).is_some_and(|plan| {
                plan.audio_delay == served.audio_delay
                    && plan.adjustments == served.adjustments
                    && plan.tone == served.tone
                    && plan.filters == served.filters
                    && plan.effects == served.effects
            })
    }

    /// Play again from the start.
    fn restart(&mut self) -> Result<(), Error> {
        self.session.seek(Seconds(0.0))?;
        self.session.play()
    }

    fn stop(mut self) {
        if let Err(err) = self.session.stop() {
            log::debug!("casting: stopping: {err}");
        }
        self.unserve();
    }

    /// End, the device left as it is for the block's next file
    /// (`Session::pass_on`).
    fn pass_on(mut self) {
        if let Err(err) = self.session.pass_on() {
            log::debug!("casting: passing on: {err}");
        }
        self.unserve();
    }

    /// Serve nothing more for the device.
    fn unserve(&mut self) {
        self.server.remove(&self.item.cast);
        if let Some(next) = self.next.take() {
            self.server.remove(&next.cast);
        }
    }

    /// The device went away, or plays something else now.
    fn over(&mut self, why: Error) -> Round {
        log::info!("casting: over: {why}");
        self.unserve();
        self.shared.lock().phase = Phase::Over(why);
        Round::Over
    }
}

/// Playing `cast` on a device that plays as `profile` says.
fn on(cast: &Cast, profile: &Profile) -> Phase {
    let plan = cast.plan();
    if profile.is_player {
        return Phase::On {
            serves: served(cast, profile),
            draws_subtitles: true,
            adjusts_picture: true,
            deblocks: true,
            debands: true,
            delays_sound: true,
            changes_sound: true,
            skips_silence: true,
        };
    }
    Phase::On {
        serves: plan.describe(),
        draws_subtitles: plan.subtitles.is_some(),
        adjusts_picture: plan.adjustments.is_some(),
        deblocks: plan.filters.deblock != Deblock::Off,
        debands: plan.filters.deband != Deband::Off,
        delays_sound: plan.audio_delay != 0.0,
        changes_sound: plan.effects.is_some(),
        skips_silence: false,
    }
}

/// How `cast` goes to a device that plays as `profile` says: as its plan
/// says, and for one that plays the media itself, what it does with its
/// video there that's less than it might: decoded in software, its HDR
/// fitted to SDR.
fn served(cast: &Cast, profile: &Profile) -> String {
    let mut served = cast.plan().describe();
    let Some(VideoPlan::Copy { stream, codec, .. }) = cast.plan().video else {
        return served;
    };
    if !profile.is_player {
        return served;
    }
    if !profile.video.contains(&codec) {
        served.push_str(", decoded in software there");
    }
    if let Some(video) = cast.media().video(stream)
        && !shows_hdr(video, profile)
    {
        served.push_str(", fitted to SDR there");
    }
    served
}

/// Whether a device that plays as `profile` says shows `video` as it is:
/// SDR, or HDR its screen shows, PQ's (HDR10's, and Dolby Vision's, which
/// a player reshapes into it) or HLG's.
fn shows_hdr(video: &VideoInfo, profile: &Profile) -> bool {
    match video.hdr {
        None => true,
        Some(Hdr::Hlg) => profile.hdr.contains(&Hdr::Hlg),
        Some(Hdr::Hdr10 | Hdr::DolbyVision) => profile.hdr.contains(&Hdr::Hdr10),
    }
}

/// What a device is told of a cast, before the block's part.
fn load_for(cast: &Cast) -> Load {
    let url = cast.url();
    Load {
        certificate: cast.certificate_of(&url).map(str::to_owned),
        url,
        mime: cast.mime().to_owned(),
        protocol_info: cast.protocol_info(),
        tags: Tags::default(),
        cover: None,
        sound: cast.plan().video.is_none(),
        duration: cast.duration(),
        live: cast.duration().is_none(),
        segments: match cast.plan().delivery {
            Delivery::Hls(segments) => Some(segments),
            _ => None,
        },
        file: match cast.plan().delivery {
            Delivery::File => true,
            Delivery::Direct => cast.media().container != Container::Hls,
            _ => false,
        },
        start: 0.0,
        autoplay: true,
        volume: 1.0,
        muted: false,
        subtitles: None,
        picture_here: false,
        starts_at_url: cast.plan().delivery.starts_at_url(),
        played: None,
        cast_id: String::new(),
    }
}

/// `picture`, the cover art of what `cast` serves, served beside it for a
/// device that shows it; none where it can't be, as the media plays
/// without.
fn cover(
    session: &dyn Session,
    server: &mut Server,
    cast: &Cast,
    picture: Option<&[u8]>,
) -> Option<Cover> {
    let picture = picture.filter(|_| session.shows_cover())?;
    server
        .add_picture(cast, picture)
        .inspect_err(|err| log::warn!("casting: can't serve the cover: {err}"))
        .ok()
        .map(|url| {
            let certificate = cast.certificate_of(&url).map(str::to_owned);
            Cover::served(picture, url, certificate)
        })
}

/// A subtitle file's encoding, read from it.
fn with_encoding(mut choice: SubtitleChoice) -> SubtitleChoice {
    if let SubtitleSource::File {
        path,
        encoding: encoding @ None,
        ..
    } = &mut choice.source
    {
        *encoding = text_encoding(path).map(str::to_owned);
    }
    choice
}

/// What a device says it's doing, as far as it can be: at a time no media
/// is, it's at its start, media longer than any, or loaded past that, it
/// says nothing of, and it plays at the nearest speed Plays plays at, or
/// its own where it says no number.
fn in_reason(status: Status) -> Status {
    let time = |time: Seconds| (0.0..=LONGEST).contains(&time.0).then_some(time);
    Status {
        position: time(status.position).unwrap_or_default(),
        duration: status.duration.and_then(time),
        loaded: status.loaded.and_then(time),
        speed: match status.speed.is_nan() {
            true => 1.0,
            false => status.speed.clamp(MIN_SPEED, MAX_SPEED),
        },
        ..status
    }
}

/// Commands as they're to be done: of seeks in a row, as a slider sends
/// them, only the last; of the volume, looping, subtitles, changes and
/// what's next asked for, and of the speeds, only the last of each, as
/// each says all there is to it and is a call to the device the others
/// would wait behind.
fn coalesce(commands: Vec<Command>) -> Vec<Command> {
    let last = |kind: fn(&Command) -> bool| commands.iter().rposition(kind);
    let volume = last(|command| matches!(command, Command::Volume { .. }));
    let looping = last(|command| matches!(command, Command::Looping(_)));
    let subtitles = last(|command| matches!(command, Command::Subtitles { .. }));
    let changes = last(|command| matches!(command, Command::Changes { .. }));
    let speed = last(|command| matches!(command, Command::Speed(_)));
    let next = last(|command| matches!(command, Command::Next(_)));
    let mut kept: Vec<Command> = Vec::with_capacity(commands.len());
    for (index, command) in commands.into_iter().enumerate() {
        let latest = match command {
            Command::Volume { .. } => volume,
            Command::Looping(_) => looping,
            Command::Subtitles { .. } => subtitles,
            Command::Changes { .. } => changes,
            Command::Speed(_) => speed,
            Command::Next(_) => next,
            _ => Some(index),
        };
        if latest != Some(index) {
            continue;
        }
        if matches!(
            (&command, kept.last()),
            (Command::Seek(_), Some(Command::Seek(_)))
        ) {
            kept.pop();
        }
        kept.push(command);
    }
    kept
}

#[cfg(test)]
#[path = "tests/link_hooks.rs"]
pub(crate) mod hooks;

#[cfg(test)]
#[path = "tests/link_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/link.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/link_samples.rs"]
mod samples;

#[cfg(test)]
#[path = "tests/link_hardware.rs"]
mod hardware;
