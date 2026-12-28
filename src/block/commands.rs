//! Changes to the playback of a block, for the shortcuts and the menu items.

use gpui::{App, ClipboardItem, Context};

use super::Block;
use super::osd::{Reel, Roll};
use super::playback::Direction;
use crate::block::tracks::{shows_forced, track_choices};
use crate::time::Seconds;
use media::chapters::{self, Chapters};
use media::tracks::TrackKind;

/// How far into a chapter, in seconds, going to the one before goes back to
/// its start instead.
const CHAPTER_RESTART: f64 = 2.0;

impl Block {
    /// Pauses the block if it plays, and otherwise starts it.
    pub fn play_pause(&mut self, cx: &mut Context<Self>) {
        if self.is_playing() {
            self.pause();
        } else {
            self.play();
        }
        cx.notify();
    }

    /// Moves playback by a number of seconds. A negative number moves it back.
    ///
    /// The local player lands on the nearest keyframe in that direction. A
    /// cast device seeks to the exact time. After one or two moves back, the
    /// subtitles can show for a while, as set in Settings.
    pub fn seek_by(&mut self, by: Seconds, cx: &mut Context<Self>) {
        if by.0 < 0.0 {
            self.go_back(by, cx);
        } else {
            self.playback.seek_by(by);
        }
        cx.notify();
    }

    /// Moves playback to `time`, here or on the cast device, and ends a drag
    /// of the seek bar.
    pub fn seek_to(&mut self, time: Seconds, cx: &mut Context<Self>) {
        self.scrub = None;
        self.playback.seek(time);
        cx.notify();
    }

    /// Moves playback to `percent` of the length of the file, from 0 to 100.
    ///
    /// If the length is not known, as for a live stream, a note says so.
    pub fn seek_to_percent(&mut self, percent: f64, cx: &mut Context<Self>) {
        match self.duration() {
            Some(duration) => self.seek_to(Seconds(duration * percent / 100.0), cx),
            None => self.note("No length to seek in", cx),
        }
    }

    /// Shows the seek bar at `time` while the user drags it.
    ///
    /// The local picture follows the drag. A cast device seeks only when the
    /// drag ends. `starts` is `true` for the first call of a drag. If the
    /// block played then, it resumes after the drag.
    pub fn scrub(&mut self, time: Seconds, starts: bool, cx: &mut Context<Self>) {
        self.scrub = Some(time.0);
        if starts {
            self.playback.begin_scrub(time);
        } else {
            self.playback.scrub(time);
        }
        cx.notify();
    }

    /// Shows the seek bar at `time` while a swipe moves it, and shows the time
    /// in a note.
    ///
    /// Otherwise this is the same as [`scrub`](method@Self::scrub).
    pub fn swipe_to(&mut self, time: Seconds, starts: bool, cx: &mut Context<Self>) {
        self.scrub(time, starts, cx);
        self.note_change(time.to_string(), cx);
    }

    /// Keeps the seek bar at `time` after a drag ends, until
    /// [`seek_to`](Self::seek_to) moves playback there.
    pub fn let_go_of_bar(&mut self, Seconds(time): Seconds, cx: &mut Context<Self>) {
        self.scrub = Some(time);
        cx.notify();
    }

    /// Copies the path of the file, or the URL of the stream, and returns the
    /// copied text.
    ///
    /// The URL is the one that was opened, so it can contain a user name and a
    /// password.
    pub fn copy_path(&self, cx: &mut App) -> String {
        let address = self.playback.local().source().address();
        cx.write_to_clipboard(ClipboardItem::new_string(address.clone()));
        address
    }

    /// Copies the playback position, such as `1:23:45`, and returns the copied
    /// text.
    pub fn copy_time(&self, cx: &mut App) -> String {
        let time = Seconds(self.position()).to_string();
        cx.write_to_clipboard(ClipboardItem::new_string(time.clone()));
        time
    }

    /// Moves a live stream to its live edge, which is the newest part, if
    /// playback is behind.
    pub fn go_live(&mut self, cx: &mut Context<Self>) {
        self.playback.go_live();
        cx.notify();
    }

    /// Returns how far a live stream plays behind its live edge, in seconds.
    ///
    /// Returns `None` for a file, and while the block casts.
    pub fn behind_live(&self) -> Option<f64> {
        self.playback
            .local()
            .behind_live()
            .filter(|_| self.casting().is_none())
    }

    /// Moves playback to the start of the file.
    pub fn restart(&mut self, cx: &mut Context<Self>) {
        self.seek(Seconds(0.0));
        cx.notify();
    }

    /// Returns the chapters of the file. The list is empty until the file is
    /// open.
    pub fn chapters(&self) -> Chapters {
        self.playback
            .local()
            .info()
            .map(|info| info.chapters.clone())
            .unwrap_or_default()
    }

    /// Returns the index of the current chapter, or `None` if there is none.
    pub fn chapter(&self) -> Option<usize> {
        chapters::at(&self.chapters(), self.position())
    }

    /// Moves playback to the start of the next chapter. If there is none, a
    /// note says so.
    pub fn next_chapter(&mut self, cx: &mut Context<Self>) {
        let chapters = self.chapters();
        match chapters::next(&chapters, self.position()) {
            Some(index) => self.go_to_chapter(index, cx),
            None if chapters.is_empty() => self.note("No chapters", cx),
            None => self.note("The last chapter", cx),
        }
    }

    /// Moves playback to the start of the current chapter, or of the previous
    /// one.
    ///
    /// The previous chapter is used in the first two seconds of a chapter. If
    /// the file has no chapters, a note says so.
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

    /// Moves playback to the start of the chapter at `index`, and shows its
    /// name in a note.
    ///
    /// If there is no such chapter, the method does nothing.
    pub fn go_to_chapter(&mut self, index: usize, cx: &mut Context<Self>) {
        let chapters = self.chapters();
        let Some(chapter) = chapters.get(index) else {
            return;
        };
        self.seek(Seconds(chapter.start));
        self.note_change(chapter.name(index), cx);
    }

    /// Pauses, and shows the next or the previous frame.
    ///
    /// This works here, and on another Plays that the block casts to. For any
    /// other device, a note says that it is not possible.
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

    /// Changes the volume by `delta`, where 1 is the volume of the file, and
    /// shows a note.
    ///
    /// The volume goes up to the maximum volume, and is always a whole percent.
    ///
    /// If `delta` is positive, this also unmutes the block.
    pub fn change_volume(&mut self, delta: f32, cx: &mut Context<Self>) {
        let volume = self.playback.local().volume() + delta;
        // Rounded, steps to full end exactly there, where nothing's limited.
        let volume = (volume * 100.0).round() / 100.0;
        self.turn_volume(volume, delta > 0.0, cx);
    }

    /// Sets the volume, from 0 to the maximum volume, and shows a note.
    ///
    /// `up` says whether the volume goes up. If it is `true`, this also
    /// unmutes the block.
    pub fn turn_volume(&mut self, volume: f32, up: bool, cx: &mut Context<Self>) {
        self.set_volume(volume);
        if up && self.playback.local().is_muted() {
            self.set_muted(false);
        }
        let volume = (self.playback.local().volume() * 100.0).round();
        self.note_change(format!("Volume {volume}%"), cx);
    }

    /// Sets the volume, from 0 to the maximum volume, without a note. A volume
    /// above 0 also unmutes the block.
    pub fn set_volume_to(&mut self, volume: f32, cx: &mut Context<Self>) {
        self.set_volume(volume);
        if volume > 0.0 && self.playback.local().is_muted() {
            self.set_muted(false);
        }
        cx.notify();
    }

    /// Sets the highest volume that the block can have, without a note.
    pub fn set_max_volume_quietly(&mut self, max: f32, cx: &mut Context<Self>) {
        self.playback.set_max_volume(max);
        cx.notify();
    }

    /// Returns `true` if the block is muted.
    pub fn is_muted(&self) -> bool {
        self.playback.local().is_muted()
    }

    /// Mutes or unmutes the block, and shows a note.
    ///
    /// `turn` gets the current state and returns the new one.
    pub fn turn_mute(&mut self, turn: impl FnOnce(bool) -> bool, cx: &mut Context<Self>) {
        let muted = turn(self.is_muted());
        self.set_muted(muted);
        self.note_change(if muted { "Muted" } else { "Unmuted" }, cx);
    }

    /// Returns `true` if the file repeats when it ends.
    pub fn is_looping(&self) -> bool {
        self.playback.is_looping()
    }

    /// Sets whether the file repeats when it ends, and shows a note.
    ///
    /// `turn` gets the current state and returns the new one.
    pub fn turn_loop(&mut self, turn: impl FnOnce(bool) -> bool, cx: &mut Context<Self>) {
        let looping = turn(self.is_looping());
        self.set_looping(looping);
        self.note_change(if looping { "Loop on" } else { "Loop off" }, cx);
    }

    /// Changes to the next track of `kind`, and rolls the reel to it.
    ///
    /// The first track follows the last. For subtitles, "Off" comes between
    /// them.
    pub fn next_track(&mut self, kind: TrackKind, cx: &mut Context<Self>) {
        self.step_track(kind, false, cx);
    }

    /// Changes to the previous track of `kind`, and rolls the reel to it.
    ///
    /// The last track comes before the first. For subtitles, "Off" comes
    /// between them.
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

    /// Plays the track with this number, as the tracks menu counts the tracks
    /// of `kind` from 1.
    ///
    /// `None` turns the subtitles off, and is valid only for subtitles.
    /// Returns `false` if the file does not have the track.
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

    /// Returns `true` if the file has subtitles, even if they do not show.
    pub fn has_subtitles(&self) -> bool {
        let info = self.playback.local().info();
        info.is_some_and(|info| info.tracks(TrackKind::Subtitle).next().is_some())
    }

    /// Returns `true` if a subtitle track shows.
    pub fn shows_subtitles(&self) -> bool {
        let info = self.playback.local().info();
        info.is_some_and(|info| info.subtitle_track.is_some())
    }

    /// Returns `true` if only the forced events of the current subtitles show.
    pub fn shows_forced_alone(&self) -> bool {
        let info = self.playback.local().info();
        info.is_some_and(|info| info.forced_subtitles)
    }

    /// Returns `true` if the current subtitles are bitmaps that can show only
    /// their forced events.
    ///
    /// For this, FFmpeg must be able to mark the forced events of their
    /// format.
    pub fn can_show_forced_alone(&self) -> bool {
        let info = self.playback.local().info();
        info.is_some_and(|info| shows_forced(&info))
    }

    /// Shows only the forced events of the current subtitles, or all events,
    /// and shows a note.
    ///
    /// `turn` gets the current state and returns the new one. If the current
    /// subtitles have no marked forced events, a note says so.
    pub fn turn_forced(&mut self, turn: impl FnOnce(bool) -> bool, cx: &mut Context<Self>) {
        let Some(info) = self.playback.local().info() else {
            return;
        };
        if !shows_forced(&info) {
            self.note("No bitmap subtitles", cx);
            return;
        }
        let alone = turn(info.forced_subtitles);
        if alone == info.forced_subtitles && !self.recap.is_showing() {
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

    /// Shows or hides the subtitles, and shows a note.
    ///
    /// `turn` gets the current state and returns the new one. To show
    /// subtitles, the method uses the track that was hidden before, or else
    /// the first track.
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
            (Some(_), true) if self.recap.is_showing() => {}
            _ => return,
        }
        let tracks: Vec<_> = info.tracks(TrackKind::Subtitle).collect();
        let hidden = self.hidden_subtitles.take();
        let shown = shown
            .or(hidden)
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
