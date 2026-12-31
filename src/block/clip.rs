//! Saving the part between A and B as a file of its own, a clip.
//!
//! [`stream_server::Clip`] does the work, in the background. A clip is saved as
//! it is, or exactly, and the block asks which if the command does not say. A
//! ring shows the progress, and its cross stops it. A clip that is stopped, or
//! that fails, leaves no file. This is also so if the block closes, or if the
//! app quits.
//!
//! The part of a stream is read again before the block asks anything, because a
//! live stream does not wait for the answers. The ring shows this too. The
//! module `clip_stream` says where the part comes from.

mod clip_stream;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use futures::StreamExt as _;
use futures::channel::{mpsc, oneshot};
use gpui::{
    AppContext as _, AsyncWindowContext, Context, PromptButton, PromptLevel, Task, WeakEntity,
    Window,
};
use stream_server::{Clip, ClipFormat, ClipRequest, ClipSource, ClipWay, Pick};

use super::Block;
use super::ab_loop::length;
use crate::block::screenshot::file_stem;
use crate::files::{self, NewFile};
use crate::resources::Resources;
use crate::time::{Clock, Seconds, clock_of_day};
use media::Source;
use media::framing::Adjustments;

/// Why a clip came to nothing, its block closed meanwhile.
const CLOSED: &str = "its block has closed";
/// Why a clip came to nothing, stopped by the user.
const STOPPED: &str = "it was stopped";
/// How long a clip is fetched or written for before its progress shows. Most
/// are done by then.
const SHOWS_AFTER: Duration = Duration::from_millis(300);
/// How much earlier than A a clip starts for that to be said, in seconds.
const EARLY: f64 = 0.05;

/// A clip that is being saved. This stops when the value is dropped.
pub struct Saving {
    stop: Arc<AtomicBool>,
    step: Step,
}

/// What saving a clip is at.
#[derive(Clone, Copy)]
enum Step {
    /// Nothing that can be told how far it is: a file is opened, or the user is
    /// asked how to save the clip.
    Waiting,
    /// The part of a stream is fetched, or the clip is written.
    Going {
        since: Instant,
        /// The part that is done, from 0 to 1.
        done: f64,
    },
}

impl Drop for Saving {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A clip that is saved.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedClip {
    /// The path of its file.
    pub path: PathBuf,
    /// The position in the file or the stream at which it starts, in seconds.
    pub from: f64,
    /// The position in the file or the stream at which it ends, in seconds.
    pub to: f64,
    /// The number of tracks that it does not have, because its format cannot
    /// hold them.
    pub left_out: usize,
}

/// How to save a clip, as far as the command says it.
#[derive(Clone, Debug, Default)]
pub struct HowToSave {
    /// The path of the new file. If it is `None`, the user picks it.
    pub path: Option<PathBuf>,
    /// Whether the clip starts and ends exactly at the points. If it is `None`,
    /// the user picks this, or, with a path, the clip is saved as it is.
    pub exact: Option<bool>,
}

/// What a clip is a part of.
#[derive(Clone)]
struct Whole {
    source: Source,
    /// The moment at which position 0 of a live stream was live. None for what
    /// has a start.
    live: Option<SystemTime>,
}

impl Whole {
    fn file(&self) -> Option<&Path> {
        match &self.source {
            Source::File(path) => Some(path),
            Source::Url(_) => None,
        }
    }

    /// The folder to suggest for a clip: that of the file, or the one for
    /// videos.
    fn folder(&self) -> PathBuf {
        let of_file = self.file().map(|file| file.parent().map(Path::to_owned));
        of_file
            .unwrap_or_else(|| dirs::video_dir().or_else(dirs::home_dir))
            .unwrap_or_else(|| "/".into())
    }

    /// The name to save the part from A to B as: its own, and the part's times,
    /// with no colons, which some file systems don't take. A live stream has
    /// the times of day.
    fn suggested_name(&self, (a, b): (f64, f64), extension: &str) -> String {
        let stem = match self.file() {
            Some(file) => (file.file_stem().unwrap_or_default())
                .to_string_lossy()
                .into_owned(),
            None => file_stem(&self.source.name()),
        };
        let time = |at: f64| match self.live {
            None => Seconds(at).to_string().replace(':', "."),
            Some(live) => {
                let Clock {
                    hours,
                    minutes,
                    seconds,
                    ..
                } = clock_of_day(moved(live, at));
                format!("{hours:02}.{minutes:02}.{seconds:02}")
            }
        };
        format!("{stem} {}-{}.{extension}", time(a), time(b))
    }
}

/// `seconds` after `at`, or before it if they are negative.
fn moved(at: SystemTime, seconds: f64) -> SystemTime {
    let by = Duration::try_from_secs_f64(seconds.abs()).unwrap_or_default();
    let moved = if seconds < 0.0 {
        at.checked_sub(by)
    } else {
        at.checked_add(by)
    };
    moved.unwrap_or(at)
}

/// The file that a clip is saved as, and how.
struct Place {
    path: PathBuf,
    /// The user said that a file at the path is to be replaced.
    may_replace: bool,
    way: ClipWay,
    format: ClipFormat,
}

impl Block {
    /// Saves the part of the file or the stream between A and B as a file of
    /// its own.
    ///
    /// This happens in the background, and the block asks for what `how` does
    /// not say. A note shows the result. The work continues even if the
    /// returned task is dropped. The task returns the clip, `None` if the user
    /// canceled, or the reason that the clip was not saved.
    ///
    /// # Errors
    ///
    /// Returns the reason if the work cannot start, for example because a point
    /// is not set. A note shows the same reason.
    pub fn save_clip(
        &mut self,
        how: HowToSave,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Result<Task<Result<Option<SavedClip>, String>>, String> {
        let request = match self.clip_request(cx) {
            Ok(request) => request,
            Err(why) => {
                self.note(why.clone(), cx);
                return Err(why);
            }
        };
        let stop = Arc::new(AtomicBool::new(false));
        self.clip = Some(Saving {
            stop: Arc::clone(&stop),
            step: Step::Waiting,
        });
        let a = request.from;
        let whole = self.whole_of_clip();
        let (tell, told) = oneshot::channel();
        cx.spawn_in(window, async move |this, cx| {
            let saved = match save(&this, request, whole, how, &stop, cx).await {
                Err(_) if stop.load(Ordering::Relaxed) => Err(STOPPED.to_owned()),
                saved => saved,
            };
            this.update(cx, |block, cx| block.clip_over(&saved, a, &stop, cx))
                .ok();
            // No one may be waiting.
            let _ = tell.send(saved);
        })
        .detach();
        Ok(cx
            .background_spawn(async move { told.await.unwrap_or_else(|_| Err(CLOSED.to_owned())) }))
    }

    /// Stops the clip that is being saved, and shows a note. Returns `false` if
    /// there is none.
    pub fn stop_clip(&mut self, cx: &mut Context<Self>) -> bool {
        let was_saving = self.clip.take().is_some();
        if was_saving {
            self.note_change("Stopped saving the clip", cx);
        } else {
            self.note("No clip is being saved", cx);
        }
        was_saving
    }

    /// Returns how much of the clip is fetched from its stream, and then how
    /// much is written, from 0 to 1. Returns `None` if neither goes on.
    pub fn clip_done(&self) -> Option<f64> {
        match self.clip.as_ref()?.step {
            Step::Waiting => None,
            Step::Going { done, .. } => Some(done),
        }
    }

    /// [`clip_done`](Self::clip_done), once it shows over the picture.
    pub(in crate::block) fn clip_shown(&self, now: Instant) -> Option<f64> {
        match self.clip.as_ref()?.step {
            Step::Going { since, done } if now.saturating_duration_since(since) >= SHOWS_AFTER => {
                Some(done)
            }
            _ => None,
        }
    }

    /// What a clip of the block is a part of.
    fn whole_of_clip(&self) -> Whole {
        let player = self.playback.local();
        let live = player.behind_live().map(|behind| {
            let edge = player.position() + behind;
            moved(SystemTime::now(), -edge)
        });
        Whole {
            source: player.source().clone(),
            live,
        }
    }

    /// The part between A and B, with the block's changes; or why there's
    /// none to save.
    fn clip_request(&self, cx: &Context<Self>) -> Result<ClipRequest, String> {
        let player = self.playback.local();
        if self.clip.is_some() {
            return Err("Already saving a clip".to_owned());
        }
        let info = player.info().ok_or("Not open yet")?;
        let (source, start) = match player.source() {
            Source::File(path) => (ClipSource::from(path.clone()), info.start),
            Source::Url(_) => clip_stream::stream(player)?,
        };
        let (Some(a), Some(b)) = self.ab_loop().points() else {
            return Err(self.how_to_set(cx));
        };
        // The delay of a track from another file isn't one of this file's.
        let is_own = |index: Option<usize>| {
            let track = info.tracks.iter().find(|track| Some(track.index) == index);
            track.is_some_and(|track| track.file.is_none())
        };
        let changes = self.clip_changes(&info, cx);
        let resources = Resources::of(cx);
        let mut request = ClipRequest {
            start: Some(start),
            video: match info.video_track {
                Some(stream) if info.has_video => Pick::Stream(stream),
                _ => Pick::Off,
            },
            // The gamma is for this screen, and the clip is shown with it too.
            adjustments: (changes.adjustments)
                .filter(|_| self.adjustments != Adjustments::default())
                .map(|adjustments| stream_server::Adjustments {
                    gamma: 1.0,
                    ..adjustments
                }),
            filters: changes.filters,
            decoders: Some(resources.media.decoders.clone()),
            encoders: resources.encoders.clone(),
            ..ClipRequest::new(source, a, b)
        };
        if is_own(info.audio_track) {
            request.audio_delay = changes.audio_delay;
        }
        if is_own(info.subtitle_track) {
            request.subtitle_delay = changes.subtitle_delay;
            request.subtitle_speed = changes.subtitle_speed;
        }
        Ok(request)
    }

    /// The clip that `stop` stops, unless it was stopped.
    fn clip_of(&mut self, stop: &Arc<AtomicBool>) -> Option<&mut Saving> {
        self.clip.as_mut().filter(|it| Arc::ptr_eq(&it.stop, stop))
    }

    /// The clip is fetched or written from now on.
    fn clip_goes_on(&mut self, stop: &Arc<AtomicBool>, done: f64, cx: &mut Context<Self>) {
        let now = ui::now(cx);
        let Some(clip) = self.clip_of(stop) else {
            return;
        };
        let since = match clip.step {
            Step::Going { since, .. } => since,
            Step::Waiting => now,
        };
        clip.step = Step::Going { since, done };
        cx.notify();
    }

    /// The clip is fetched, and nothing of it is written yet.
    fn clip_waits(&mut self, stop: &Arc<AtomicBool>, cx: &mut Context<Self>) {
        if let Some(clip) = self.clip_of(stop) {
            clip.step = Step::Waiting;
            cx.notify();
        }
    }

    /// Say how saving the clip from `a` went, and let it go, unless it was
    /// stopped, and maybe another begun, meanwhile.
    fn clip_over(
        &mut self,
        saved: &Result<Option<SavedClip>, String>,
        a: f64,
        stop: &Arc<AtomicBool>,
        cx: &mut Context<Self>,
    ) {
        match saved {
            Ok(None) => {}
            Ok(Some(clip)) => self.note_change(note(clip, a), cx),
            // Said as it was stopped.
            Err(_) if stop.load(Ordering::Relaxed) => {}
            Err(why) => {
                log::warn!("could not save a clip: {why}");
                self.note(format!("Can't save the clip: {why}"), cx);
            }
        }
        if self.clip_of(stop).is_some() {
            self.clip = None;
            cx.notify();
        }
    }
}

/// Shows how far the clip that `stop` stops is, as `progress` says, until that
/// ends.
async fn show_progress(
    this: &WeakEntity<Block>,
    mut progress: mpsc::UnboundedReceiver<f64>,
    stop: &Arc<AtomicBool>,
    cx: &mut AsyncWindowContext,
) {
    this.update(cx, |block, cx| {
        block.clip_goes_on(stop, 0.0, cx);
        // Drawn again for its progress to show, with nothing playing too.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOWS_AFTER).await;
            this.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
    })
    .ok();
    while let Some(done) = progress.next().await {
        this.update(cx, |block, cx| block.clip_goes_on(stop, done, cx))
            .ok();
    }
}

/// Tells `told` how far something is, at each percent.
fn each_percent(told: mpsc::UnboundedSender<f64>) -> impl FnMut(f64) {
    let mut percent = None;
    move |done: f64| {
        let now = Some((done * 100.0) as u8);
        if now != percent {
            percent = now;
            told.unbounded_send(done).ok();
        }
    }
}

/// Opens the clip that `request` asks for. The part of a stream is fetched for
/// that.
async fn open(
    this: &WeakEntity<Block>,
    request: ClipRequest,
    stop: &Arc<AtomicBool>,
    cx: &mut AsyncWindowContext,
) -> Result<Clip, String> {
    let is_fetched = matches!(request.source, ClipSource::Stream(_));
    let stopped = Arc::clone(stop);
    let (told, progress) = mpsc::unbounded();
    let opening =
        cx.background_spawn(async move { Clip::open(request, stopped, each_percent(told)) });
    if is_fetched {
        show_progress(this, progress, stop, cx).await;
        this.update(cx, |block, cx| block.clip_waits(stop, cx)).ok();
    }
    opening.await.map_err(|err| err.to_string())
}

/// Save what `request` says of `whole` as `how` does, asking for the rest,
/// until `stop`. None if the user cancels.
async fn save(
    this: &WeakEntity<Block>,
    request: ClipRequest,
    whole: Whole,
    how: HowToSave,
    stop: &Arc<AtomicBool>,
    cx: &mut AsyncWindowContext,
) -> Result<Option<SavedClip>, String> {
    let part = (request.from, request.to);
    let is_changed = request.adjustments.is_some();
    let clip = open(this, request, stop, cx).await?;
    let way = match how.exact {
        Some(true) if clip.can_be_exact() => ClipWay::Exact,
        Some(true) if clip.has_video() => {
            return Err("this computer can't encode its video".to_owned());
        }
        None if how.path.is_none() && clip.can_be_exact() => {
            match ask_way(&clip, &whole, part, is_changed, cx).await {
                Some(way) => way,
                None => return Ok(None),
            }
        }
        _ => ClipWay::AsItIs,
    };
    let best = clip.format(way).ok_or("no format can hold its video")?;
    let (path, may_replace) = match how.path {
        Some(path) => (path, false),
        None => {
            let folder = whole.folder();
            let name = whole.suggested_name(part, best.extension(clip.has_video()));
            let picked = cx
                .update(|_, cx| cx.prompt_for_new_path(&folder, Some(&name)))
                .map_err(|_| CLOSED)?;
            match picked.await {
                // The dialog asks before it replaces a file.
                Ok(Ok(Some(path))) => (path, true),
                Ok(Err(err)) => return Err(format!("{err:#}")),
                Ok(Ok(None)) | Err(_) => return Ok(None),
            }
        }
    };
    let place = placed(&clip, way, best, path, may_replace)?;
    write(this, clip, whole, place, stop, cx).await.map(Some)
}

/// Write `clip`, a part of `whole`, to its place, and show how far it is.
async fn write(
    this: &WeakEntity<Block>,
    clip: Clip,
    whole: Whole,
    place: Place,
    stop: &Arc<AtomicBool>,
    cx: &mut AsyncWindowContext,
) -> Result<SavedClip, String> {
    let path = place.path.clone();
    let new = cx
        .update(|_, cx| NewFile::new(path.clone(), cx))
        .map_err(|_| CLOSED)?;
    let (told, progress) = mpsc::unbounded();
    let saving = cx.background_spawn(async move {
        if (whole.file()).is_some_and(|file| files::is_same(&place.path, file)) {
            return Err("it can't replace the file that it is a part of".to_owned());
        }
        if !place.may_replace && place.path.symlink_metadata().is_ok() {
            return Err(format!("{} is there already", files::shown(&place.path)));
        }
        let written = new.create().map_err(|err| err.to_string())?;
        let saved = clip.save(place.way, place.format, written, each_percent(told));
        let saved = saved.map_err(|err| err.to_string())?;
        new.finish().map_err(|err| err.to_string())?;
        Ok(saved)
    });
    show_progress(this, progress, stop, cx).await;
    let saved = saving.await?;
    log::info!("saved a clip to {}", path.display());
    Ok(SavedClip {
        path,
        from: saved.from,
        to: saved.to,
        left_out: saved.left_out,
    })
}

/// Ask how to save `clip`, of the `part` of `whole` between A and B. None if
/// the user cancels.
async fn ask_way(
    clip: &Clip,
    whole: &Whole,
    part: (f64, f64),
    is_changed: bool,
    cx: &mut AsyncWindowContext,
) -> Option<ClipWay> {
    let (question, detail) = question(whole, part, clip.starts(ClipWay::AsItIs), is_changed);
    let answers = [
        PromptButton::ok("As It Is"),
        PromptButton::new("Exact"),
        PromptButton::cancel("Cancel"),
    ];
    let answer = cx
        .update(|window, cx| {
            window.prompt(PromptLevel::Info, &question, Some(&detail), &answers, cx)
        })
        .ok()?;
    match answer.await {
        Ok(0) => Some(ClipWay::AsItIs),
        Ok(1) => Some(ClipWay::Exact),
        _ => None,
    }
}

/// What the user is asked of the part of `whole` from A to B, which starts at
/// `starts` as it is. `is_changed` if the user changed the picture.
fn question(whole: &Whole, (a, b): (f64, f64), starts: f64, is_changed: bool) -> (String, String) {
    let question = match whole.live {
        // Its positions count from when it was opened.
        Some(_) => format!("How should the {} from A to B be saved?", length(b - a)),
        None => format!("How should {}–{} be saved?", Seconds(a), Seconds(b)),
    };
    let whole = match whole.file() {
        Some(_) => "file",
        None => "stream",
    };
    let early = a - starts;
    let mut detail = if early > EARLY {
        format!(
            "As it is, the clip keeps the quality of the {whole}, but it starts {} before A. Exact \
             starts it at A, and encodes its video again.",
            length(early),
        )
    } else {
        format!(
            "As it is, the clip keeps the quality of the {whole}, but it can end a few frames \
             after B. Exact ends it at B, and encodes its video again."
        )
    };
    if is_changed {
        detail.push_str(" Only Exact has your changes to the picture.");
    }
    (question, detail)
}

/// Where `clip` goes when it's saved as `path`: in the format that its
/// extension names, or in `best` if it has none.
fn placed(
    clip: &Clip,
    way: ClipWay,
    best: ClipFormat,
    path: PathBuf,
    may_replace: bool,
) -> Result<Place, String> {
    let named = path
        .extension()
        .map(|extension| ClipFormat::of_extension(&extension.to_string_lossy()));
    let place = match named {
        None => Place {
            path: files::with_suffix(&path, &format!(".{}", best.extension(clip.has_video()))),
            // No one was asked about a file of this name.
            may_replace: false,
            way,
            format: best,
        },
        Some(None) => return Err("a clip is an MP4, MOV or MKV file".to_owned()),
        Some(Some(format)) => Place {
            path,
            may_replace,
            way,
            format,
        },
    };
    if clip.left_out(way, place.format).is_none() {
        return Err(format!(
            "{} can't hold it, but {} can",
            place.format.name(),
            best.name()
        ));
    }
    Ok(place)
}

/// What a note says of `clip`: where it is, how much before `a` it starts, and
/// what it lacks.
fn note(clip: &SavedClip, a: f64) -> String {
    let mut note = match clip.path.parent().and_then(Path::file_name) {
        Some(folder) => format!("Clip saved to {}", folder.to_string_lossy()),
        None => "Clip saved".to_owned(),
    };
    if a - clip.from > EARLY {
        note.push_str(&format!(", from {} before A", length(a - clip.from)));
    }
    match clip.left_out {
        0 => {}
        1 => note.push_str(", without 1 track that it can't hold"),
        count => note.push_str(&format!(", without {count} tracks that it can't hold")),
    }
    note
}

#[cfg(test)]
#[path = "tests/clip.rs"]
mod tests;
