//! Synchronization of the sound and the subtitles with the picture.
//!
//! The shortcuts and the menu items move the sound or the subtitles earlier or
//! later. A block can also fit the subtitles to the speech in the sound by
//! itself. If the subtitles were timed for a video with another frame rate,
//! this also changes their speed.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures::channel::oneshot;
use gpui::{AppContext as _, Context, Task};

use super::Block;
use crate::progress::Kept;
use crate::time::Seconds;
use media::decoder::MediaInfo;
use media::fitting::{self, Fit, Speed, Unfit};
use media::{Player, Source};

/// Why a sync came to nothing, its block closed meanwhile.
const CLOSED: &str = "its block has closed";

/// The delays of the sound and the subtitles in seconds, and the speed of the
/// subtitles.
///
/// A negative delay means earlier.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Delays {
    pub audio: f64,
    pub subtitles: f64,
    pub subtitle_speed: Speed,
}

impl Delays {
    /// Returns the values that `player` uses now.
    pub fn of(player: &Player) -> Self {
        Self {
            audio: player.audio_delay(),
            subtitles: player.subtitle_delay(),
            subtitle_speed: player.subtitle_speed(),
        }
    }

    /// Returns the values that were stored for a file.
    pub fn kept(kept: &Kept) -> Self {
        Self {
            audio: kept.audio_delay,
            subtitles: kept.subtitle_delay,
            subtitle_speed: kept.subtitle_speed,
        }
    }

    /// Returns these values, with `before` in place of the ones that are not
    /// set.
    ///
    /// `before` has the values of the previous file. The delay and the speed
    /// of the subtitles count as one value.
    pub fn or(self, before: Self) -> Self {
        let own = (self.subtitles, self.subtitle_speed) != (0.0, Speed::AsTimed);
        let subtitles = if own { self } else { before };
        Self {
            audio: if self.audio == 0.0 {
                before.audio
            } else {
                self.audio
            },
            ..subtitles
        }
    }
}

/// A search for the best fit of the subtitles, which runs in the background.
/// It stops when this value is dropped.
pub struct Syncing(Arc<AtomicBool>);

impl Drop for Syncing {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Where track `index` of `info`, opened from `path`, is read from: a file, its
/// stream, and where the media starts in that, in its timestamps. None for
/// captions, which have no stream of their own.
pub(super) fn stream_of(
    path: &Path,
    info: &MediaInfo,
    index: usize,
) -> Option<(PathBuf, usize, f64)> {
    let track = info.tracks.iter().find(|track| track.index == index)?;
    if track.captions.is_some() {
        return None;
    }
    Some(match &track.file {
        Some(file) => (file.path.clone(), file.stream, 0.0),
        None => (path.to_path_buf(), index, info.start),
    })
}

/// What's fitted: the subtitle track, by its index among the tracks; the
/// sound's stream and the subtitles', each a file's stream and where the
/// media starts in it, in its timestamps; and the video's frames a second.
struct Job {
    index: usize,
    sound: (PathBuf, usize, f64),
    subtitles: (PathBuf, usize, f64),
    frame_rate: Option<f64>,
}

impl Job {
    /// Fitting the subtitles playing in `info`, opened from `path`, to its
    /// sound playing; or why they can't be.
    fn of(path: &Path, info: &MediaInfo) -> Result<Self, &'static str> {
        let stream = |index| stream_of(path, info, index);
        let index = info.subtitle_track.ok_or("No subtitles showing")?;
        Ok(Self {
            index,
            subtitles: stream(index).ok_or("Can't sync captions")?,
            sound: info.audio_track.and_then(stream).ok_or("No audio")?,
            frame_rate: info.frame_rate,
        })
    }

    fn run(&self, stop: &AtomicBool) -> Result<Fit, String> {
        let (path, stream, start) = &self.subtitles;
        let subtitles = (path.as_path(), *stream, *start);
        let (path, stream, start) = &self.sound;
        let sound = (path.as_path(), *stream, *start);
        match fitting::sync(sound, subtitles, self.frame_rate, stop) {
            Ok(Ok(fit)) => Ok(fit),
            Ok(Err(unfit)) => Err(unfit_text(unfit).to_owned()),
            Err(err) => Err(format!("{err:#}")),
        }
    }
}

impl Block {
    /// Moves the sound later by a number of seconds. A negative number moves
    /// it earlier.
    pub fn shift_audio(&mut self, Seconds(step): Seconds, cx: &mut Context<Self>) {
        let delay = self.playback.local().audio_delay() + step;
        self.set_audio_delay(Seconds(delay), cx);
    }

    /// Sets how long after the picture the sound is heard, in seconds. A
    /// negative delay is before the picture.
    ///
    /// A note shows the new delay. If there is no sound, a note says so and
    /// nothing changes.
    pub fn set_audio_delay(&mut self, Seconds(delay): Seconds, cx: &mut Context<Self>) {
        if !self.playback.local().has_audio() {
            self.note("No audio", cx);
            return;
        }
        self.playback
            .set_audio_delay(Seconds(to_milliseconds(delay)));
        self.send_cast_changes(cx);
        let note = format!(
            "Audio delay {}",
            delay_text(self.playback.local().audio_delay())
        );
        self.note_change(note, cx);
    }

    /// Moves the subtitles later by a number of seconds. A negative number
    /// moves them earlier.
    pub fn shift_subtitles(&mut self, Seconds(step): Seconds, cx: &mut Context<Self>) {
        let delay = self.playback.local().subtitle_delay() + step;
        self.set_subtitle_delay(Seconds(delay), cx);
    }

    /// Fits the current subtitles to the speech in the current sound, in the
    /// background.
    ///
    /// This sets the delay of the subtitles. It also sets their speed, if they
    /// were timed for a video with another frame rate. Notes show the start
    /// and the result. The work continues even if the returned task is
    /// dropped.
    ///
    /// The task returns the fit, or the reason that none was found. Nothing
    /// changes if the block plays another file or shows other subtitles by
    /// then.
    ///
    /// # Errors
    ///
    /// Returns the reason if the work cannot start, for example because no
    /// subtitles show. A note shows the same reason.
    pub fn sync_subtitles(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Result<Task<Result<Fit, String>>, &'static str> {
        let job = match self.sync_job() {
            Ok(job) => job,
            Err(why) => {
                self.note(why, cx);
                return Err(why);
            }
        };
        let begun = Arc::new(AtomicBool::new(false));
        self.syncing = Some(Syncing(begun.clone()));
        let subtitles = job.index;
        let stop = begun.clone();
        let found = cx.background_spawn(async move { job.run(&stop) });
        self.note_change("Syncing subtitles to the sound…", cx);
        let (tell, told) = oneshot::channel();
        cx.spawn(async move |this, cx| {
            let found = found.await;
            let done = this
                .update(cx, |block, cx| {
                    // Unless it's let go of what it began meanwhile.
                    let syncing = block.syncing.as_ref();
                    if !syncing.is_some_and(|syncing| Arc::ptr_eq(&syncing.0, &begun)) {
                        return Err("it plays something else now".to_owned());
                    }
                    block.syncing = None;
                    block.synced(found, subtitles, cx)
                })
                .unwrap_or_else(|_| Err(CLOSED.to_owned()));
            // No one may be waiting.
            let _ = tell.send(done);
        })
        .detach();
        Ok(cx
            .background_spawn(async move { told.await.unwrap_or_else(|_| Err(CLOSED.to_owned())) }))
    }

    /// What `sync_subtitles` fits, or why it can't.
    fn sync_job(&self) -> Result<Job, &'static str> {
        let player = self.playback.local();
        let Source::File(path) = player.source() else {
            return Err("Can't sync a stream's subtitles");
        };
        if self.syncing.is_some() {
            return Err("Already syncing subtitles");
        }
        let info = player.info().ok_or("Not open yet")?;
        Job::of(path, &info)
    }

    /// Show subtitle track `index` as `found` fits it, if it still shows;
    /// a note says what it found, or why not.
    fn synced(
        &mut self,
        found: Result<Fit, String>,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Result<Fit, String> {
        let showing = self
            .playback
            .local()
            .info()
            .and_then(|info| info.subtitle_track);
        if showing != Some(index) {
            return Err("other subtitles show now".to_owned());
        }
        let fit = match found {
            Ok(fit) => fit,
            Err(why) => {
                self.note(format!("Can't sync subtitles: {why}"), cx);
                return Err(why);
            }
        };
        self.sync_to(fit, cx);
        Ok(fit)
    }

    /// Applies `fit` to the subtitles, which sets their speed and their delay.
    /// A note shows the values.
    pub fn sync_to(&mut self, fit: Fit, cx: &mut Context<Self>) {
        self.playback.set_subtitle_speed(fit.speed);
        self.playback
            .set_subtitle_delay(Seconds(to_milliseconds(fit.offset)));
        self.send_cast_changes(cx);
        let note = format!("Subtitles synced: {}", sync_text(fit.speed, fit.offset));
        self.note_change(note, cx);
    }

    /// Returns the subtitles to their own times, without a delay and at their
    /// original speed.
    pub fn reset_subtitle_sync(&mut self, cx: &mut Context<Self>) {
        if self.has_subtitles() {
            self.playback.set_subtitle_speed(Speed::AsTimed);
        }
        self.set_subtitle_delay(Seconds(0.0), cx);
    }

    /// Sets how long after their times the subtitles show, in seconds. A
    /// negative delay is before their times.
    ///
    /// A note shows the new delay. If there are no subtitles, a note says so
    /// and nothing changes.
    pub fn set_subtitle_delay(&mut self, Seconds(delay): Seconds, cx: &mut Context<Self>) {
        if !self.has_subtitles() {
            self.note("No subtitles", cx);
            return;
        }
        self.playback
            .set_subtitle_delay(Seconds(to_milliseconds(delay)));
        self.send_cast_changes(cx);
        let note = format!(
            "Subtitle delay {}",
            delay_text(self.playback.local().subtitle_delay())
        );
        self.note_change(note, cx);
    }
}

/// Why subtitles weren't fitted, as a note says it.
fn unfit_text(unfit: Unfit) -> &'static str {
    match unfit {
        Unfit::FewLines => "too few lines to tell",
        Unfit::NoSpeech => "too little speech to fit them to",
        Unfit::NoMatch => "they don't match the speech",
    }
}

/// Subtitles' speed and delay, as a note and the console say them:
/// `+1.2 s`, or `25 → 23.976 fps, −300 ms`.
pub(super) fn sync_text(speed: Speed, delay: f64) -> String {
    let delay = delay_text(delay);
    match speed.text() {
        Some(speed) => format!("{speed}, {delay}"),
        None => delay,
    }
}

/// Rounded to whole milliseconds, so steps add up exactly.
fn to_milliseconds(seconds: f64) -> f64 {
    (seconds * 1000.0).round() / 1000.0
}

/// A delay as a note says it: `+200 ms`, `−1.25 s`, `0 ms`.
fn delay_text(seconds: f64) -> String {
    let milliseconds = (seconds * 1000.0).round() as i64;
    let sign = match milliseconds.signum() {
        1 => "+",
        -1 => "−",
        _ => "",
    };
    let milliseconds = milliseconds.abs();
    if milliseconds < 1000 {
        return format!("{sign}{milliseconds} ms");
    }
    let seconds = format!("{:.3}", milliseconds as f64 / 1000.0);
    let seconds = seconds.trim_end_matches('0').trim_end_matches('.');
    format!("{sign}{seconds} s")
}

#[cfg(test)]
#[path = "tests/sync.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/sync_samples.rs"]
mod samples;
