//! A block's link to the device it casts to. Every call to a device may wait
//! on the network, so the session runs apart from the windows, as a task
//! on a thread of its own, or in a test on gpui's background executor: the
//! block sends it what to do and reads what the device last said, showing
//! what it asked for until the device has done it. The task does a round
//! (`Worker::serve_once`) as each command comes, and else as often as the
//! device is asked what it's doing, by the executor's timer and its time:
//! in a test, the time the test moves on.

use std::net::SocketAddr;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use filters::{Deblock, Filters};
use futures::StreamExt as _;
use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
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
use crate::settings::SubtitleStyle;
use crate::time::Seconds;
use media::Tags;
use media::decoder::pool;
use media::framing;
use media::hdr::ToneMapping;
use media::tempo::{MAX_SPEED, MIN_SPEED};
use media::text_encoding;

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

/// What to cast.
#[derive(Clone, Debug)]
pub struct Request {
    pub source: Source,
    /// What a device shows of it: titled by its file's name where its tags
    /// give it no title.
    pub tags: Tags,
    /// Its cover art, a JPEG or a PNG, for a device to show.
    pub cover: Option<Arc<[u8]>>,
    pub video: Pick,
    pub audio: Pick,
    pub subtitles: Option<SubtitleChoice>,
    /// Where to start, in seconds.
    pub start: f64,
    pub autoplay: bool,
    pub volume: f32,
    pub muted: bool,
    pub looping: bool,
    /// How fast it plays, told to a device that plays the media itself:
    /// others play at their own speed.
    pub speed: f64,
    /// Only the sound goes: the picture plays here, following the device.
    pub picture_here: bool,
    /// What is done to the media on its way.
    pub changes: Changes,
    /// Which block casts it: the same for each file it plays, for a device
    /// that plays them all in one place (`peers::Load::cast`).
    pub cast_id: String,
}

/// What a block does to what it plays, done to the media on its way to a
/// device where it can be.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Changes {
    /// Seconds the sound plays after the picture (negative: before it).
    pub audio_delay: f64,
    /// Seconds subtitles show after their times (negative: before them),
    /// once `subtitle_speed` has moved them.
    pub subtitle_delay: f64,
    /// What subtitles' times are multiplied by to show: 1 as they're
    /// timed.
    pub subtitle_speed: f64,
    /// What is done to the picture, where the video can be re-encoded.
    pub adjustments: Option<Adjustments>,
    /// What the viewer changed about the picture, after the media's own
    /// turns: for a device that plays the media as it is, another Plays.
    pub picture: framing::Adjustments,
    /// How HDR is fitted to SDR, where it's re-encoded so: by the video's
    /// own curves, where it gives them and this says (Dolby Vision's for
    /// each shot, else HDR10+'s for each scene), else by one of Plays'.
    pub tone: ToneMapping,
    /// What's done to the video's frames first, where it's re-encoded for
    /// something else: deinterlaced, deblocked.
    pub filters: Filters,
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
            ..request
        }
    }
}

/// Subtitles to send along.
#[derive(Clone, PartialEq, Debug)]
pub struct SubtitleChoice {
    /// A file's encoding is found on the link's thread, as that reads it.
    pub source: SubtitleSource,
    pub language: Option<String>,
    pub name: String,
    pub style: SubtitleStyle,
    /// How text subtitles are drawn into the video, where they are.
    pub text: Option<TextDrawing>,
}

/// How a cast is going.
#[derive(Clone, PartialEq, Debug)]
pub enum Phase {
    Connecting,
    /// Playing there, the media served as `serves` says: "as is",
    /// "repackaged", "re-encoded to H.264, subtitles drawn in", "as is,
    /// decoded in software there". A device that plays the media itself
    /// shows the subtitles, adjusts, deblocks and delays it there.
    On {
        serves: String,
        /// Whether the subtitles are drawn into its video.
        draws_subtitles: bool,
        /// Whether the picture is adjusted as it is here.
        adjusts_picture: bool,
        /// Whether the picture is deblocked, as it may be here.
        deblocks: bool,
        /// Whether the sound is delayed as it is here.
        delays_sound: bool,
    },
    /// Over: the device went away, or wouldn't play it.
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
}

/// What the block last asked for: where the device should be, and whether
/// it should play.
#[derive(Clone, Copy, Debug)]
struct Asked {
    position: f64,
    playing: bool,
}

pub struct Link {
    device: Device,
    commands: UnboundedSender<Asking>,
    /// Set as the link goes, so the media isn't read on for it.
    cancel: Arc<AtomicBool>,
    /// Set for the device to be left as it is once the link goes
    /// (`pass_on`).
    passing_on: Arc<AtomicBool>,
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
    /// Connect to `device`, have `server` serve the media for it and load
    /// it there, all in the link's task on `executor`. Dropping the link
    /// stops it.
    pub fn start(
        target: Arc<dyn Target>,
        device: Device,
        server: Arc<Server>,
        request: Request,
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
        }));
        let asked = Asked {
            position: request.start,
            playing: request.autoplay,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let passing_on = Arc::new(AtomicBool::new(false));
        let spawned = {
            let device = device.clone();
            let shared = Arc::clone(&shared);
            let served = (server, Arc::clone(&cancel));
            let passing = Arc::clone(&passing_on);
            let name = decoders::thread_name("cast to", &device.name);
            let looping = executor.clone();
            Hooked::apart(name, executor, async move {
                let link = (&*target, &device, served);
                run(link, request, (receiver, passing), shared, &looping).await;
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
            cancel,
            passing_on,
            shared,
            sent: 0,
            asked,
            file: 0,
            executor: executor.clone(),
            task,
        }
    }

    /// Stop the device, and hand back the task stopping it, to wait for.
    pub fn stop(mut self) -> Option<Task<()>> {
        self.task.take()
    }

    /// Once the link goes, leave the device as it is, for the block's next
    /// file, which it casts there once that's known: a device that plays
    /// each file of a block in one place plays it there
    /// (`Session::pass_on`). Others stop, as they would.
    pub fn pass_on(&self) {
        self.passing_on.store(true, Ordering::Relaxed);
    }

    pub fn device(&self) -> &Device {
        &self.device
    }

    pub fn phase(&self) -> Phase {
        self.shared.lock().phase.clone()
    }

    /// What last went wrong, once.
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

    pub fn position(&self) -> f64 {
        self.shown().0
    }

    pub fn is_playing(&self) -> bool {
        self.shown().1
    }

    /// It plays, and has been seen moving on from where it was told to
    /// be: a picture here follows it then, and waits for it before.
    pub fn is_moving(&self) -> bool {
        let shared = self.shared.lock();
        shared.done >= self.sent
            && shared.moving
            && shared
                .status
                .is_some_and(|(status, _)| status.state == State::Playing)
    }

    /// How far into the media the device has loaded on from where it is,
    /// if it says so. Told to go before where it was as it said that, or
    /// past what it had loaded, it's to say it anew first.
    pub fn loaded(&self) -> Option<f64> {
        let position = self.position();
        let (status, _) = self.shared.lock().status?;
        let loaded = status.loaded?.0;
        (status.position.0..loaded)
            .contains(&position)
            .then_some(loaded)
    }

    /// Played to the end.
    pub fn has_ended(&self) -> bool {
        let shared = self.shared.lock();
        shared.done >= self.sent
            && shared
                .status
                .is_some_and(|(status, _)| status.state == State::Ended)
    }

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

    /// Whether the device can be given what to play next (`give_next`).
    pub fn takes_next(&self) -> bool {
        self.shared.lock().takes_next
    }

    /// Have the device go on to `next` by itself once what it plays ends,
    /// in place of what it was given before; or, with none, not to. It
    /// changes nothing of what plays, so it isn't waited for.
    pub fn give_next(&self, next: Option<Request>) {
        let next = Command::Next(next.map(Box::new));
        let _ = self.commands.unbounded_send((self.file, next));
    }

    /// What the device went on to by itself, of what it was given to play
    /// next, once: all the link says is of that from then on, and all
    /// that's asked of it is for that.
    pub fn take_went_on(&mut self) -> Option<Source> {
        let shared = self.shared.lock();
        let before = std::mem::replace(&mut self.file, shared.file);
        (before != shared.file).then(|| shared.went_on_to.clone())?
    }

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

    pub fn set_volume(&mut self, volume: f32, muted: bool) {
        let (position, playing) = self.shown();
        self.send(
            Command::Volume { volume, muted },
            Asked { position, playing },
        );
    }

    /// Play `speed` times as fast, where the device plays the media
    /// itself; others play at their own speed.
    pub fn set_speed(&mut self, speed: f64) {
        let (position, playing) = self.shown();
        self.send(Command::Speed(speed), Asked { position, playing });
    }

    /// Pause, and show the next frame, or the one before where not
    /// `forward`, where the device plays the media itself.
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

    pub fn set_looping(&mut self, looping: bool) {
        let (position, playing) = self.shown();
        self.send(Command::Looping(looping), Asked { position, playing });
    }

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

    /// Delay or adjust the media as `changes` says: loaded again from
    /// where it is, if that's other than it was served.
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

    /// Play other video or sound: the media loaded again from where it is.
    pub fn reload(&mut self, video: Pick, audio: Pick) {
        let (position, playing) = self.shown();
        self.send(
            Command::Reload {
                video,
                audio,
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
        self.cancel.store(true, Ordering::Relaxed);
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
        let (done, ended) = futures::channel::oneshot::channel::<()>();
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
/// stops the device unless the block passes it on (`passing_on`), or the
/// device goes away.
async fn run(
    (target, device, served): (&dyn Target, &Device, (Arc<Server>, Arc<AtomicBool>)),
    request: Request,
    (mut commands, passing_on): (UnboundedReceiver<Asking>, Arc<AtomicBool>),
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
            Either::Left((None, _)) if passing_on.load(Ordering::Relaxed) => {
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
    /// `session` plays as `profile` says; unless `cancel` is set
    /// meanwhile.
    fn serve(
        session: &dyn Session,
        profile: &Profile,
        (server, cancel): (&Server, &Arc<AtomicBool>),
        address: SocketAddr,
        request: Request,
    ) -> Result<Self, Error> {
        // A player reads a file's subtitles itself.
        let subtitles = match profile.player {
            true => request.subtitles,
            false => request.subtitles.map(with_encoding),
        };
        let cast_request = request.changes.asked_in(CastRequest {
            subtitles: subtitles.as_ref().map(|choice| choice.source.clone()),
            text: subtitles.as_ref().and_then(|choice| choice.text.clone()),
            video: request.video,
            audio: request.audio,
            // Casting shares decoders and room on the GPU with playback.
            decoders: pool::global(),
            ..CastRequest::new(request.source, profile.clone())
        });
        let cast = server
            .add_unless(cast_request.clone(), address, cancel)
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
        if !profile.player {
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
    server: Arc<Server>,
    /// Set as the link goes: the media isn't read on for it.
    cancel: Arc<AtomicBool>,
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
        served: (Arc<Server>, Arc<AtomicBool>),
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
        (server, cancel): (Arc<Server>, Arc<AtomicBool>),
        request: Request,
        shared: Arc<Mutex<Shared>>,
    ) -> Result<Self, Error> {
        let session = target.connect(device)?;
        let profile = session.profile();
        let (video, audio) = (request.video, request.audio);
        let (changes, speed) = (request.changes, request.speed);
        let looping = request.looping;
        let served = (&*server, &cancel);
        let item = Item::serve(&*session, &profile, served, device.address, request)?;
        let mut worker = Self {
            session,
            profile,
            server,
            cancel,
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
        if worker.profile.player {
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
        if self.cancel.load(Ordering::Relaxed) {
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
        if !self.session.went_on() {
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
        let served = (&*self.server, &self.cancel);
        let next = next
            .filter(|_| self.session.takes_next())
            .map(|next| Item::serve(&*self.session, &self.profile, served, self.address, next))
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
            Command::Subtitles { subtitles, .. } if self.profile.player => {
                self.item.subtitles = subtitles.map(|choice| *choice);
                self.item.request.subtitles = self
                    .item
                    .subtitles
                    .as_ref()
                    .map(|choice| choice.source.clone());
                let subtitles = self.played_subtitles();
                self.tell_played(|played| played.subtitles = subtitles)
            }
            Command::Reload { video, audio, .. } if self.profile.player => {
                self.item.request.video = video;
                self.item.request.audio = audio;
                self.tell_played(|played| {
                    played.video = video;
                    played.audio = audio;
                })
            }
            Command::Changes { changes, .. } if self.profile.player => {
                self.item.request = changes.asked_in(self.item.request.clone());
                self.tell_played(|played| played.changes = changes)
            }
            Command::Speed(speed) if self.profile.player => {
                self.tell_played(|played| played.speed = speed)
            }
            Command::Step { forward } if self.profile.player => {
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
                start,
                autoplay,
            } => {
                let request = CastRequest {
                    video,
                    audio,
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
    fn played_subtitles(&self) -> Option<PlayedSubtitles> {
        let choice = self.item.subtitles.as_ref()?;
        let cast = &self.item.cast;
        let certificate = |url: &str| cast.certificate_of(url).map(str::to_owned);
        let beside = |path: &std::path::Path| {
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
        let planned = self.item.cast.planned(&request);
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
            .set_subtitles(&self.item.cast, request.subtitles.clone())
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
            .add_unless(request.clone(), self.address, &self.cancel)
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
                &self.server,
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
            && self.item.cast.planned(request).is_some_and(|plan| {
                plan.audio_delay == served.audio_delay
                    && plan.adjustments == served.adjustments
                    && plan.tone == served.tone
                    && plan.filters == served.filters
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
    if profile.player {
        return Phase::On {
            serves: served(cast, profile),
            draws_subtitles: true,
            adjusts_picture: true,
            deblocks: true,
            delays_sound: true,
        };
    }
    Phase::On {
        serves: plan.describe(),
        draws_subtitles: plan.subtitles.is_some(),
        adjusts_picture: plan.adjustments.is_some(),
        deblocks: plan.filters.deblock != Deblock::Off,
        delays_sound: plan.audio_delay != 0.0,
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
    if !profile.player {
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
        starts_at_url: matches!(cast.plan().delivery, Delivery::Sound(_)),
        played: None,
        cast_id: String::new(),
    }
}

/// `picture`, the cover art of what `cast` serves, served beside it for a
/// device that shows it; none where it can't be, as the media plays
/// without.
fn cover(
    session: &dyn Session,
    server: &Server,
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
