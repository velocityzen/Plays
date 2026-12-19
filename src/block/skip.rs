//! Skip: what shows low on the right over a file's picture, and what
//! pressing it does, decided from plain values: where the file is, its
//! chapters, whether it has a picture, what comes after it and whether
//! going on to that is called off. Skip Intro and Skip Credits play on
//! past them, as its chapters mark them. Next Episode, a video's only,
//! plays the next file: past credits it ends with, and over its last
//! seconds as it goes on to it, counting them down, as Settings say. The
//! same decides whether a file plays on once it ends. The block's button (`button`), `block.playback.skip` and
//! `block.inspect` all go by what it says.

use gpui::{App, Context};

use super::Block;
use crate::settings::Settings;
use crate::time::Seconds;
use media::chapters::{self, Chapter, Part};

/// How long before its end a video counts down to the next file.
pub const COUNTDOWN: f64 = 15.;
/// How long a video is, at the least, for it to count down: a shorter one
/// would count down most of the way through.
pub const LEAST: f64 = 60.;
/// How near its end skipping goes for it to count as going to the end:
/// past credits that run to it, the next episode plays instead.
const AT_END: f64 = 0.5;

/// What Skip shows, and what pressing it does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Skip {
    /// Skip Intro or Skip Credits: plays on from this time, past them.
    Past(Part, f64),
    /// Next Episode: plays the next file. While the file goes on to it by
    /// itself, over a video's last seconds, the seconds left (`countdown`),
    /// counted down by a ring whose cross calls going on off.
    Next { countdown: Option<f64> },
}

impl Skip {
    /// What its button says.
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
    /// A next file it goes on to once it ends: the next in its playlist,
    /// or, as Settings say, its next episode, the file in its folder
    /// numbered one more.
    GoesOn,
    /// Its next episode, played only by hand: Settings say not to go on
    /// to it.
    ByHand,
    /// Nothing: it's the last in its playlist, or, without one, none in
    /// its folder is numbered one more.
    #[default]
    Nothing,
}

impl After {
    /// After a file in a playlist: its `next` file, gone on to, whatever
    /// Settings say, as it was put there to play.
    pub fn in_playlist(next: bool) -> After {
        if next { After::GoesOn } else { After::Nothing }
    }

    /// After a file without one: its `next_episode` in its folder, a
    /// video's, gone on to as Settings say (`play_next_episode`), or
    /// played by hand.
    pub fn in_folder(next_episode: bool, play_next_episode: bool) -> After {
        match (next_episode, play_next_episode) {
            (false, _) => After::Nothing,
            (true, true) => After::GoesOn,
            (true, false) => After::ByHand,
        }
    }
}

/// A file as it plays: all Skip decides from.
#[derive(Clone, Debug, Default)]
pub struct State {
    pub chapters: Vec<Chapter>,
    pub position: f64,
    /// How long it is, once known.
    pub duration: Option<f64>,
    /// Whether it has a picture: only a video shows Next Episode.
    pub video: bool,
    pub after: After,
    /// Whether going on to the next file is called off for it.
    pub stays: bool,
    /// Whether Next Episode counts down over its last seconds as it goes
    /// on, as Settings say: else they show nothing, unless going on is
    /// called off.
    pub countdown: bool,
}

impl State {
    /// What Skip shows, and what pressing it does, if anything: Next
    /// Episode over a video's last seconds as it goes on to the next file
    /// (`last_seconds`); else past the intro or credits playing or, past
    /// credits that run to its end, Next Episode, a video's, where there's
    /// one, by hand or not.
    pub fn skip(&self) -> Option<Skip> {
        if let Some(next) = self.last_seconds() {
            return Some(next);
        }
        let (part, to) = chapters::skip(&self.chapters, self.position)?;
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
    /// say (`countdown`).
    fn last_seconds(&self) -> Option<Skip> {
        if !self.video || !self.goes_on() {
            return None;
        }
        last_seconds(self.position, self.duration?, self.stays)
            .filter(|_| self.countdown || self.stays)
    }

    /// Whether it goes on to a next file once it ends, as Stay on This
    /// File calls off (`Block::stay`); with nothing to go on to,
    /// there's nothing to call off.
    pub fn goes_on(&self) -> bool {
        self.after == After::GoesOn
    }

    /// Whether the next file plays once it ends: it goes on, and that's
    /// not called off.
    pub fn plays_on(&self) -> bool {
        self.goes_on() && !self.stays
    }
}

/// What a video `duration` long, at `position`, going on to a next file,
/// shows over its last `COUNTDOWN` seconds: Next Episode, counting them
/// down, or, once going on is called off (`stays`), not, through its end.
/// None for one `LEAST` long or shorter, or before them.
pub fn last_seconds(position: f64, duration: f64, stays: bool) -> Option<Skip> {
    let left = duration - position;
    if duration <= LEAST || left > COUNTDOWN {
        None
    } else if stays {
        Some(Skip::Next { countdown: None })
    } else {
        (left > 0.).then_some(Skip::Next {
            countdown: Some(left),
        })
    }
}

/// The seconds the countdown shows with `left`: whole, rounded up, so it
/// starts at `COUNTDOWN` and ends at 1.
pub fn seconds(left: f64) -> u32 {
    left.ceil() as u32
}

/// How much of the way round its ring is with `left`: all of it at the
/// start of the countdown, none at its end.
pub fn ring(left: f64) -> f32 {
    (left / COUNTDOWN).clamp(0., 1.) as f32
}

impl Block {
    /// What comes after its file: the next in its playlist, if it has one,
    /// else, if it's a `video`, its next episode in its folder
    /// (`next_episode`).
    fn after(&self, video: bool, cx: &App) -> After {
        match self.around.playlist() {
            Some(playlist) => After::in_playlist(playlist.beside(1).is_some()),
            None => After::in_folder(
                video && self.next_episode().is_some(),
                cx.global::<Settings>().play_next_episode,
            ),
        }
    }

    /// Where it is and what comes after it: all Skip decides from.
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
        }
    }

    /// What Skip shows now, and pressing it does, if anything, as
    /// `State::skip` says.
    pub fn skip_now(&self, cx: &App) -> Option<Skip> {
        self.skip_state(cx).skip()
    }

    /// Skip as `skip_now` says, or say there's nothing to.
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

    /// Whether going on to the next file at its end is called off, for this
    /// file.
    pub fn stays(&self) -> bool {
        self.around.stays()
    }

    /// Stop at the end of this file rather than go on to the next, or say
    /// nothing goes on.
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
