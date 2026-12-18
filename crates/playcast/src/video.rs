//! The window's right column: what plays, fitted to it with black around
//! it, and its subtitles over it, as plain text. It draws a picture each
//! frame while it plays; where its player waits for more, the picture
//! holds. Its speaker plays the sound of what it shows.

use std::sync::Arc;
use std::time::Instant;

use gpui::{
    Div, InteractiveElement, ObjectFit, ParentElement, Styled, StyledImage, Window, div, img, px,
};

use crate::picture::Light;
use crate::screen::{Frame, Screen};
use crate::session::{Session, Shared};
use crate::speaker::Speaker;

/// What the right column shows.
pub struct Video {
    speaker: Option<Speaker>,
    /// The screen it shows, and the picture drawn last.
    screen: Option<Shared>,
    shown: Option<Frame>,
    subtitles: Subtitles,
}

impl Video {
    pub fn new(speaker: Option<Speaker>) -> Self {
        Self {
            speaker,
            screen: None,
            shown: None,
            subtitles: Subtitles::default(),
        }
    }

    /// The picture it shows: its size, and its light.
    pub fn picture(&self) -> Option<(u32, u32, Light)> {
        self.shown
            .as_ref()
            .map(|shown| (shown.width, shown.height, shown.light))
    }

    /// The column, for `session` at `now`.
    pub fn render(&mut self, session: &Session, now: Instant, window: &mut Window) -> Div {
        if session.screen != self.screen {
            self.screen.clone_from(&session.screen);
            self.subtitles = Subtitles::default();
            if let Some(shown) = self.shown.take() {
                let _ = window.drop_image(shown.image);
            }
            if let Some(speaker) = &self.speaker {
                speaker.play(
                    self.screen
                        .as_ref()
                        .map(|Shared(screen)| Arc::clone(screen)),
                );
            }
        }
        let mut text = None;
        if let (Some(Shared(screen)), Some(playback)) = (&self.screen, &session.playback) {
            let position = playback.position(now);
            let rate = playback.playhead.rate;
            let playing = rate > 0.0 && !playback.playhead.waiting && playback.failed.is_none();
            screen.follow(now, position, playing);
            let clock = if playing {
                screen.clock(now, position, rate)
            } else {
                position
            };
            if let Some(frame) = screen.picture_at(clock) {
                let same = self
                    .shown
                    .as_ref()
                    .is_some_and(|shown| Arc::ptr_eq(&shown.image, &frame.image));
                if !same && let Some(old) = self.shown.replace(frame) {
                    let _ = window.drop_image(old.image);
                }
            }
            text = self.subtitles.at(screen, clock);
            if playing {
                window.request_animation_frame();
            }
        }
        let column = div()
            .debug_selector(|| "video".into())
            .relative()
            .flex_1()
            // As wide as the window leaves it, not as its picture.
            .min_w_0()
            .h_full()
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

/// A cue: when it shows, and its text.
#[derive(Clone, PartialEq, Debug)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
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

/// The cues of WebVTT `files`, each once: a cue that runs on past its
/// segment is in the next one's too.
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

/// The text of `cues` that shows at `clock`, a line each.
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
