//! The Skip button: what it shows, and what it does.
//!
//! The button shows at the lower right over the picture. Skip Intro and Skip
//! Credits move playback past those chapters. Next Episode, which is only for
//! video, plays the next file. It shows during credits at the end of the file.
//! It also shows in the last seconds, with a countdown if Settings say so. It
//! does not show there while Loop is on, because the file then starts again.
//!
//! The decision depends only on the values in [`State`]. The same values
//! decide whether the next file plays after the end. The button, the command
//! `block.playback.skip` and `block.inspect` all use this module.

use gpui::{App, Context};

use super::Block;
use crate::settings::Settings;
use crate::time::Seconds;
use media::chapters::{Chapters, Part};

/// How long before the end of a video the countdown to the next file starts,
/// in seconds.
pub const COUNTDOWN: f64 = 15.;
/// The minimum length for a countdown, in seconds. A video must be longer than
/// this.
///
/// In a shorter video, the countdown takes too large a part of the time.
pub const MIN_DURATION: f64 = 60.;
/// How near its end skipping goes for it to count as going to the end:
/// past credits that run to it, the next episode plays instead.
const AT_END: f64 = 0.5;

/// What the Skip button shows, and what it does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Skip {
    /// Skip Intro or Skip Credits. Playback moves to this time in seconds,
    /// which is after that part.
    Past(Part, f64),
    /// Next Episode. The next file plays.
    ///
    /// `countdown` is the number of seconds until the next file starts by
    /// itself. It is `None` if there is no countdown. The countdown shows as a
    /// ring, with a cross that cancels the next file.
    Next { countdown: Option<f64> },
}

impl Skip {
    /// Returns the text of the button.
    pub fn label(self) -> &'static str {
        match self {
            Skip::Past(Part::Intro, _) => "Skip Intro",
            Skip::Past(Part::Credits, _) => "Skip Credits",
            Skip::Next { .. } => "Next Episode",
        }
    }
}

/// What comes after a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum After {
    /// The next file plays when this one ends.
    ///
    /// This is the next file in the playlist. Without a playlist, it is the
    /// next episode in the folder, if Settings say so.
    GoesOn,
    /// There is a next episode, but Settings say that it does not play by
    /// itself.
    ByHand,
    /// Nothing. There is no next file in the playlist, or no next episode in
    /// the folder.
    #[default]
    Nothing,
}

impl After {
    /// Returns what comes after a file in a playlist. `next` is `true` if the
    /// playlist has another file.
    ///
    /// The next file of a playlist always plays, whatever Settings say.
    pub fn in_playlist(next: bool) -> After {
        if next { After::GoesOn } else { After::Nothing }
    }

    /// Returns what comes after a file that is not in a playlist.
    ///
    /// `next_episode` is `true` if the folder has a next episode, and
    /// `play_next_episode` is the setting to play it by itself.
    pub fn in_folder(next_episode: bool, play_next_episode: bool) -> After {
        match (next_episode, play_next_episode) {
            (false, _) => After::Nothing,
            (true, true) => After::GoesOn,
            (true, false) => After::ByHand,
        }
    }
}

/// The state of a file from which the Skip button is decided.
#[derive(Clone, Debug, Default)]
pub struct State {
    pub chapters: Chapters,
    pub position: f64,
    /// The length of the file in seconds, or `None` if it is not known.
    pub duration: Option<f64>,
    /// Whether the file has a picture. Next Episode shows only for a video.
    pub video: bool,
    pub after: After,
    /// Whether the user canceled the next file for this file.
    pub stays: bool,
    /// Whether Next Episode shows a countdown in the last seconds, as Settings
    /// say.
    ///
    /// Without the countdown, nothing shows in the last seconds, unless the
    /// user canceled the next file.
    pub countdown: bool,
    /// Whether the file starts again at its end.
    ///
    /// Its last seconds then do not lead to the next file, so nothing shows in
    /// them. The next file still plays if this one fails.
    pub loops: bool,
}

impl State {
    /// Returns what the Skip button shows now, or `None` if it does not show.
    ///
    /// The last seconds of a video come first, if the next file plays by
    /// itself and the video does not loop. Otherwise the button skips the
    /// current intro or credits. If the credits continue to the end of a video,
    /// the button is Next Episode, if there is one.
    pub fn skip(&self) -> Option<Skip> {
        if let Some(next) = self.last_seconds() {
            return Some(next);
        }
        let (part, to) = self.chapters.skip(self.position)?;
        let ends = self.duration.is_some_and(|duration| to > duration - AT_END);
        match (ends, part) {
            (false, _) => Some(Skip::Past(part, to)),
            (true, Part::Credits) if self.video && self.after != After::Nothing => {
                Some(Skip::Next { countdown: None })
            }
            (true, _) => None,
        }
    }

    /// Next Episode over its last seconds, if it's a video going on to the
    /// next file, as `last_seconds` says, counting down only as Settings
    /// say (`countdown`). Not while it loops: it starts again instead.
    fn last_seconds(&self) -> Option<Skip> {
        if !self.video || self.loops || !self.goes_on() {
            return None;
        }
        last_seconds(self.position, self.duration?, self.stays)
            .filter(|_| self.countdown || self.stays)
    }

    /// Returns `true` if there is a next file that plays after this one.
    ///
    /// The value stays `true` after the user canceled it with Stay on This
    /// File (`Block::stay`).
    pub fn goes_on(&self) -> bool {
        self.after == After::GoesOn
    }

    /// Returns `true` if the next file plays when this one ends. The user has
    /// not canceled it.
    pub fn plays_on(&self) -> bool {
        self.goes_on() && !self.stays
    }
}

/// Returns what a video shows in its last [`COUNTDOWN`] seconds, if a next
/// file follows it.
///
/// This is Next Episode with a countdown. If `stays` is `true`, it has no
/// countdown and shows until the end. `position` and `duration` are in
/// seconds. Returns `None` before the last seconds, and for a video that is
/// not longer than [`MIN_DURATION`].
pub fn last_seconds(position: f64, duration: f64, stays: bool) -> Option<Skip> {
    let left = duration - position;
    if duration <= MIN_DURATION || left > COUNTDOWN {
        None
    } else if stays {
        Some(Skip::Next { countdown: None })
    } else {
        (left > 0.).then_some(Skip::Next {
            countdown: Some(left),
        })
    }
}

/// Returns the number that the countdown shows when `left` seconds are left.
///
/// The value is rounded up, so the countdown goes from [`COUNTDOWN`] to 1.
pub fn seconds(left: f64) -> u32 {
    left.ceil() as u32
}

/// Returns the part of the countdown ring to draw when `left` seconds are
/// left.
///
/// It is 1 at the start of the countdown, and 0 at the end.
pub fn ring(left: f64) -> f32 {
    (left / COUNTDOWN).clamp(0., 1.) as f32
}

impl Block {
    /// What comes after its file: nothing while a part of it repeats, as it
    /// doesn't end; else the next in its playlist, if it has one, or, if
    /// it's a `video`, its next episode in its folder (`next_episode`).
    fn after(&self, video: bool, cx: &App) -> After {
        if self.ab_loop().repeats() {
            return After::Nothing;
        }
        match self.around.playlist() {
            Some(playlist) => After::in_playlist(playlist.beside(1).is_some()),
            None => After::in_folder(
                video && self.next_episode().is_some(),
                cx.global::<Settings>().play_next_episode,
            ),
        }
    }

    /// Returns the state from which the Skip button is decided.
    pub fn skip_state(&self, cx: &App) -> State {
        let video = (self.playback.local().info()).is_some_and(|info| info.has_video);
        State {
            chapters: self.chapters(),
            position: self.position(),
            duration: self.duration(),
            video,
            after: self.after(video, cx),
            stays: self.around.stays(),
            countdown: cx.global::<Settings>().next_episode_countdown,
            loops: self.is_looping(),
        }
    }

    /// Returns what the Skip button shows now, or `None` if it does not show
    /// (see [`State::skip`]).
    pub fn skip_now(&self, cx: &App) -> Option<Skip> {
        self.skip_state(cx).skip()
    }

    /// Does what the Skip button does now. If there is nothing to skip, a note
    /// says so.
    pub fn skip(&mut self, cx: &mut Context<Self>) {
        match self.skip_now(cx) {
            Some(Skip::Past(_, to)) => {
                self.seek(Seconds(to));
                cx.notify();
            }
            Some(Skip::Next { .. }) => self.open_next_episode(cx),
            None => self.note("Nothing to skip", cx),
        }
    }

    /// Play the next episode, as `after` finds it.
    pub(in crate::block) fn open_next_episode(&mut self, cx: &mut Context<Self>) {
        if self.around.has_playlist() {
            self.open_neighbor(1, cx);
        } else if let Some(next) = self.next_episode().map(ToOwned::to_owned) {
            self.play_instead(next, cx);
        }
    }

    /// Returns `true` if the user canceled the next file for the current file.
    pub fn stays(&self) -> bool {
        self.around.stays()
    }

    /// Cancels the next file, so that playback stops at the end of the current
    /// file.
    ///
    /// If no file plays next, a note says so.
    pub fn stay(&mut self, cx: &mut Context<Self>) {
        if self.skip_state(cx).goes_on() {
            self.around.stay();
            cx.notify();
        } else {
            self.note("Nothing plays next", cx);
        }
    }
}

#[cfg(test)]
#[path = "tests/skip.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/skip_properties.rs"]
mod properties;
