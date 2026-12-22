//! What the playback shortcuts do to a block.

use gpui::{App, ClipboardItem, Context};

use super::Block;
use super::osd::{Reel, Roll};
use super::playback::Direction;
use crate::block::tracks::{shows_forced, track_choices};
use crate::time::Seconds;
use media::chapters::{self, Chapter};
use media::tracks::TrackKind;

/// How far into a chapter, in seconds, going to the one before goes back to
/// its start instead.
const CHAPTER_RESTART: f64 = 2.0;

impl Block {
    pub fn play_pause(&mut self, cx: &mut Context<Self>) {
        if self.is_playing() {
            self.pause();
        } else {
            self.play();
        }
        cx.notify();
    }

    pub fn seek_by(&mut self, by: Seconds, cx: &mut Context<Self>) {
        self.playback.seek_by(by);
        cx.notify();
    }

    /// Play from `time`, in seconds, here or there (each stops at the
    /// end): where the seek bar was let go, say, which shows it until then.
    pub fn seek_to(&mut self, time: Seconds, cx: &mut Context<Self>) {
        self.scrub = None;
        self.playback.seek(time);
        cx.notify();
    }

    /// Play from `percent` of the way through its file, here or there, as
    /// its seek bar has it there; with no length known, as for a live
    /// stream, it says so.
    pub fn seek_to_percent(&mut self, percent: f64, cx: &mut Context<Self>) {
        match self.duration() {
            Some(duration) => self.seek_to(Seconds(duration * percent / 100.0), cx),
            None => self.note("No length to seek in", cx),
        }
    }

    /// Show the seek bar at `time` as it's dragged there, the picture
    /// following it here (or, while it casts, waiting for it): from where
    /// the drag `starts`, it plays on once it's let go if it played.
    pub fn scrub(&mut self, time: Seconds, starts: bool, cx: &mut Context<Self>) {
        self.scrub = Some(time.0);
        if starts {
            self.playback.begin_scrub(time);
        } else {
            self.playback.scrub(time);
        }
        cx.notify();
    }

    /// Show the seek bar at `time` as a swipe takes it there, as `scrub`
    /// does, noting where it is.
    pub fn swipe_to(&mut self, time: Seconds, starts: bool, cx: &mut Context<Self>) {
        self.scrub(time, starts, cx);
        self.note_change(time.to_string(), cx);
    }

    /// The seek bar was let go at `time`: it shows there until it plays
    /// from there, as `seek_to` has it.
    pub fn let_go_of_bar(&mut self, Seconds(time): Seconds, cx: &mut Context<Self>) {
        self.scrub = Some(time);
        cx.notify();
    }

    /// Copy the file's path, or the stream's URL as it was opened, its
    /// user and password too; what was copied.
    pub fn copy_path(&self, cx: &mut App) -> String {
        let address = self.playback.local().source().address();
        cx.write_to_clipboard(ClipboardItem::new_string(address.clone()));
        address
    }

    /// Copy where it is, as its bar says, such as 1:23:45; what was copied.
    pub fn copy_time(&self, cx: &mut App) -> String {
        let time = Seconds(self.position()).to_string();
        cx.write_to_clipboard(ClipboardItem::new_string(time.clone()));
        time
    }

    /// Play a live stream from where it is now, if it's behind.
    pub fn go_live(&mut self, cx: &mut Context<Self>) {
        self.playback.go_live();
        cx.notify();
    }

    /// How far behind its live edge a live stream plays, in seconds; none
    /// for a file.
    pub fn behind_live(&self) -> Option<f64> {
        self.playback
            .local()
            .behind_live()
            .filter(|_| self.casting().is_none())
    }

    pub fn restart(&mut self, cx: &mut Context<Self>) {
        self.seek(Seconds(0.0));
        cx.notify();
    }

    /// The file's chapters, once it's open.
    pub fn chapters(&self) -> Vec<Chapter> {
        self.playback
            .local()
            .info()
            .map(|info| info.chapters.clone())
            .unwrap_or_default()
    }

    /// The chapter it's in.
    pub fn chapter(&self) -> Option<usize> {
        chapters::at(&self.chapters(), self.position())
    }

    /// Go to the start of the next chapter.
    pub fn next_chapter(&mut self, cx: &mut Context<Self>) {
        let chapters = self.chapters();
        match chapters::next(&chapters, self.position()) {
            Some(index) => self.go_to_chapter(index, cx),
            None if chapters.is_empty() => self.note("No chapters", cx),
            None => self.note("The last chapter", cx),
        }
    }

    /// Back to the start of this chapter, or of the one before near its
    /// start.
    pub fn previous_chapter(&mut self, cx: &mut Context<Self>) {
        let chapters = self.chapters();
        match chapters::previous(&chapters, self.position(), CHAPTER_RESTART) {
            Some(index) => self.go_to_chapter(index, cx),
            None if chapters.is_empty() => self.note("No chapters", cx),
            None => {
                self.seek(Seconds(0.0));
                cx.notify();
            }
        }
    }

    /// Play from the start of chapter `index`, saying which it is.
    pub fn go_to_chapter(&mut self, index: usize, cx: &mut Context<Self>) {
        let chapters = self.chapters();
        let Some(chapter) = chapters.get(index) else {
            return;
        };
        self.seek(Seconds(chapter.start));
        self.note_change(chapter.name(index), cx);
    }

    /// Pause and show the next frame or the one before, as `direction`
    /// says: here, or on another Plays it casts to.
    pub fn step_frame(&mut self, direction: Direction, cx: &mut Context<Self>) {
        if let Some(device) = self.casting()
            && !device.kind.plays_itself()
        {
            let note = format!("Can't step through frames on {}", device.name);
            self.note(note, cx);
            return;
        }
        if self.playback.step_frame(direction) {
            cx.notify();
        }
    }

    pub fn change_volume(&mut self, delta: f32, cx: &mut Context<Self>) {
        let volume = (self.playback.local().volume() + delta).clamp(0.0, 1.0);
        self.turn_volume(volume, delta > 0.0, cx);
    }

    /// Turn the volume to `volume`, from 0 to 1, noting it; turned `up`,
    /// it's no longer muted.
    pub fn turn_volume(&mut self, volume: f32, up: bool, cx: &mut Context<Self>) {
        self.set_volume(volume);
        if up && self.playback.local().is_muted() {
            self.set_muted(false);
        }
        self.note_change(format!("Volume {}%", (volume * 100.0).round()), cx);
    }

    /// Set the volume, from 0 to 1; above none, it's no longer muted.
    pub fn set_volume_to(&mut self, volume: f32, cx: &mut Context<Self>) {
        self.set_volume(volume);
        if volume > 0.0 && self.playback.local().is_muted() {
            self.set_muted(false);
        }
        cx.notify();
    }

    pub fn is_muted(&self) -> bool {
        self.playback.local().is_muted()
    }

    /// Mute the block, or play its sound again, as `turn` has it, given
    /// whether it's muted; noted either way.
    pub fn turn_mute(&mut self, turn: impl FnOnce(bool) -> bool, cx: &mut Context<Self>) {
        let muted = turn(self.is_muted());
        self.set_muted(muted);
        self.note_change(if muted { "Muted" } else { "Unmuted" }, cx);
    }

    pub fn is_looping(&self) -> bool {
        self.playback.local().is_looping()
    }

    /// Play the file again from the start at its end, or stop there, as
    /// `turn` has it, given whether it does; noted either way.
    pub fn turn_loop(&mut self, turn: impl FnOnce(bool) -> bool, cx: &mut Context<Self>) {
        let looping = turn(self.is_looping());
        self.set_looping(looping);
        self.note_change(if looping { "Loop on" } else { "Loop off" }, cx);
    }

    /// Play the next track of a kind, after the last one going back to the
    /// first (and, for subtitles, to none), and roll the reel to it.
    pub fn next_track(&mut self, kind: TrackKind, cx: &mut Context<Self>) {
        self.step_track(kind, false, cx);
    }

    /// Play the track of a kind before this one, before the first going
    /// to the last (and, for subtitles, from none), and roll the reel to it.
    pub fn previous_track(&mut self, kind: TrackKind, cx: &mut Context<Self>) {
        self.step_track(kind, true, cx);
    }

    fn step_track(&mut self, kind: TrackKind, back: bool, cx: &mut Context<Self>) {
        let Some(info) = self.playback.local().info() else {
            return;
        };
        let choices = track_choices(&info, kind);
        if choices.iter().all(|choice| choice.index.is_none()) {
            let note = match kind {
                TrackKind::Video => "No video tracks",
                TrackKind::Audio => "No audio tracks",
                TrackKind::Subtitle => "No subtitles",
            };
            self.note(note, cx);
            return;
        }
        let selected = info.selected(kind);
        let count = choices.len();
        let at = match choices.iter().position(|choice| choice.index == selected) {
            Some(at) if back => (at + count - 1) % count,
            Some(at) => (at + 1) % count,
            None if back => count - 1,
            None => 0,
        };
        self.select_track(kind, choices[at].index, cx);
        if kind == TrackKind::Subtitle {
            self.hidden_subtitles = None;
        }
        let rows = choices.iter().map(Into::into).collect();
        self.roll_reel(Reel::round(rows, at, Roll::going(back)), cx);
    }

    /// Play track `number` (from 1) of a kind, as the tracks menu numbers
    /// them, or no subtitles (`None`). Whether the file has that track.
    pub fn select_track_number(
        &mut self,
        kind: TrackKind,
        number: Option<usize>,
        cx: &mut Context<Self>,
    ) -> bool {
        let index = match number {
            None if kind == TrackKind::Subtitle => None,
            None => return false,
            Some(number) => {
                let info = self.playback.local().info();
                let track = info.as_ref().and_then(|info| {
                    let at = number.checked_sub(1)?;
                    info.tracks(kind).nth(at).map(|track| track.index)
                });
                match track {
                    Some(index) => Some(index),
                    None => return false,
                }
            }
        };
        self.select_track(kind, index, cx);
        cx.notify();
        true
    }

    /// Whether the file has subtitles, showing or not.
    pub fn has_subtitles(&self) -> bool {
        let info = self.playback.local().info();
        info.is_some_and(|info| info.tracks(TrackKind::Subtitle).next().is_some())
    }

    /// Whether a subtitle track shows.
    pub fn shows_subtitles(&self) -> bool {
        let info = self.playback.local().info();
        info.is_some_and(|info| info.subtitle_track.is_some())
    }

    /// Whether the subtitles showing show their forced events alone.
    pub fn shows_forced_alone(&self) -> bool {
        let info = self.playback.local().info();
        info.is_some_and(|info| info.forced_subtitles)
    }

    /// Whether the subtitles showing are bitmaps whose events FFmpeg
    /// marks forced, which can show alone.
    pub fn shows_pictures(&self) -> bool {
        let info = self.playback.local().info();
        info.is_some_and(|info| shows_forced(&info))
    }

    /// Show the forced events alone of the bitmap subtitles showing, or
    /// all of them, as `turn` has it, given whether they do: nothing if
    /// they're as it has them, or none show that FFmpeg marks forced.
    pub fn turn_forced(&mut self, turn: impl FnOnce(bool) -> bool, cx: &mut Context<Self>) {
        let Some(info) = self.playback.local().info() else {
            return;
        };
        if !shows_forced(&info) {
            self.note("No bitmap subtitles", cx);
            return;
        }
        let alone = turn(info.forced_subtitles);
        if alone == info.forced_subtitles {
            return;
        }
        self.show_forced(alone, cx);
        let note = if alone {
            "Forced subtitles only"
        } else {
            "All subtitles"
        };
        self.note_change(note, cx);
    }

    /// Hide the subtitles showing, or show the ones hidden (or the first),
    /// as `turn` has it, given whether any show: nothing if they're as
    /// it has them.
    pub fn turn_subtitles(&mut self, turn: impl FnOnce(bool) -> bool, cx: &mut Context<Self>) {
        let Some(info) = self.playback.local().info() else {
            return;
        };
        let shown = info.subtitle_track;
        match (shown, turn(shown.is_some())) {
            (Some(index), false) => {
                self.hidden_subtitles = Some(index);
                self.select_track(TrackKind::Subtitle, None, cx);
                self.note_change("Subtitles hidden", cx);
                return;
            }
            (None, true) => {}
            _ => return,
        }
        let tracks: Vec<_> = info.tracks(TrackKind::Subtitle).collect();
        let shown = self
            .hidden_subtitles
            .take()
            .and_then(|index| tracks.iter().position(|t| t.index == index))
            .or((!tracks.is_empty()).then_some(0));
        match shown {
            Some(i) => {
                let index = tracks[i].index;
                self.select_track(TrackKind::Subtitle, Some(index), cx);
                self.note_change(format!("Subtitles: {}", tracks[i].label(i + 1)), cx);
            }
            None => self.note("No subtitles", cx),
        }
    }
}

#[cfg(test)]
#[path = "tests/commands.rs"]
mod tests;
