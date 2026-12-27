//! The video area in the center column of the window.
//!
//! It shows the video with black around it, and the subtitles over it as plain
//! text. While the media plays, each frame of the window draws the current
//! picture. While the player waits for data, the last picture stays.
//!
//! The sound of the session plays through the speaker even if the window does
//! not draw.

use std::sync::Arc;
use std::time::Instant;

use gpui::{
    Div, InteractiveElement, ObjectFit, ParentElement, Styled, StyledImage, Window, div, img, px,
};

use crate::picture::Light;
use crate::screen::{Frame, Screen};
use crate::session::{Session, Shared};
use crate::speaker::Speaker;

/// The state of the video area.
pub struct Video {
    speaker: Option<Speaker>,
    /// The screen it shows, and the picture drawn last.
    screen: Option<Shared>,
    shown: Option<Frame>,
    subtitles: Subtitles,
}

impl Video {
    /// Creates an empty video area. With `None` as `speaker`, no sound plays.
    pub fn new(speaker: Option<Speaker>) -> Self {
        Self {
            speaker,
            screen: None,
            shown: None,
            subtitles: Subtitles::default(),
        }
    }

    /// Returns the width, the height and the dynamic range of the shown
    /// picture, or `None` if there is no picture.
    pub fn picture(&self) -> Option<(u32, u32, Light)> {
        self.shown
            .as_ref()
            .map(|shown| (shown.width, shown.height, shown.light))
    }

    /// Returns the speaker, or `None` if there is none.
    #[cfg(test)]
    pub fn speaker(&self) -> Option<&Speaker> {
        self.speaker.as_ref()
    }

    /// Plays the sound of `session`, and stops the sound of the previous one.
    pub fn hear(&self, session: &Session) {
        if let Some(speaker) = &self.speaker {
            let screen = session.screen.as_ref();
            speaker.play(screen.map(|Shared(screen)| Arc::clone(screen)));
        }
    }

    /// Draws the video area for `session` at the time `now`.
    pub fn render(&mut self, session: &Session, now: Instant, window: &mut Window) -> Div {
        if session.screen != self.screen {
            self.screen.clone_from(&session.screen);
            self.subtitles = Subtitles::default();
            if let Some(shown) = self.shown.take() {
                let _ = window.drop_image(shown.image);
            }
        }
        let mut text = None;
        if let (Some(Shared(screen)), Some(playback)) = (&self.screen, &session.playback) {
            let clock = screen.clock(now);
            if let Some(frame) = screen.advance_to(clock) {
                let same = self
                    .shown
                    .as_ref()
                    .is_some_and(|shown| Arc::ptr_eq(&shown.image, &frame.image));
                if !same && let Some(old) = self.shown.replace(frame) {
                    let _ = window.drop_image(old.image);
                }
            }
            text = self.subtitles.at(screen, clock);
            if playback.moving().rate() > 0.0 {
                window.request_animation_frame();
            }
        }
        let column = div()
            .debug_selector(|| "video".into())
            .relative()
            .flex_1()
            .w_full()
            .bg(gpui::black());
        let picture = self.shown.as_ref().map(|shown| {
            img(Arc::clone(&shown.image))
                .size_full()
                .object_fit(ObjectFit::Contain)
        });
        let subtitles = text.map(|text| {
            div()
                .absolute()
                .bottom(px(24.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .px_2()
                        .bg(gpui::black().opacity(0.6))
                        .text_color(gpui::white())
                        .text_xl()
                        .text_center()
                        .child(text),
                )
        });
        column.children(picture).children(subtitles)
    }
}

/// The subtitles' cues, read from the WebVTT that came.
#[derive(Default)]
struct Subtitles {
    /// How many of the cues' files it read.
    read: usize,
    cues: Vec<Cue>,
}

/// A subtitle cue, which is a text with the time at which it shows.
#[derive(Clone, PartialEq, Debug)]
pub struct Cue {
    /// The start time in seconds.
    pub start: f64,
    /// The end time in seconds.
    pub end: f64,
    /// The text, without formatting.
    pub text: String,
}

impl Subtitles {
    /// What shows at `clock` of the cues `screen` has.
    fn at(&mut self, screen: &Screen, clock: f64) -> Option<String> {
        let files = screen.cues();
        if files.len() != self.read {
            self.cues = read_cues(files.iter().map(|file| &**file));
            self.read = files.len();
        }
        shown_at(&self.cues, clock)
    }
}

/// Reads the cues from the texts of WebVTT files.
///
/// A cue that continues into the next segment is in both files. It is returned
/// only once. A text that is not WebVTT is skipped.
pub fn read_cues<'a>(files: impl Iterator<Item = &'a str>) -> Vec<Cue> {
    let mut cues: Vec<Cue> = Vec::new();
    for file in files {
        let Some(file) = subtitles::webvtt::File::read(file) else {
            continue;
        };
        for shown in file.cues {
            let cue = Cue {
                start: shown.start,
                end: shown.end,
                text: shown.text.text,
            };
            if !cues.contains(&cue) {
                cues.push(cue);
            }
        }
    }
    cues
}

/// Returns the text to show at the position `clock`, in seconds.
///
/// Several cues are joined with line breaks. Returns `None` if no cue shows.
pub fn shown_at(cues: &[Cue], clock: f64) -> Option<String> {
    let lines: Vec<&str> = cues
        .iter()
        .filter(|cue| cue.start <= clock && clock < cue.end)
        .map(|cue| cue.text.as_str())
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

#[cfg(test)]
#[path = "tests/video.rs"]
mod tests;
