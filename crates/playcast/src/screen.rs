//! What a device shows and plays of what it decoded: the pictures and the
//! sound ahead of where it plays. Its decoder's thread puts them in, and
//! waits for room; its window takes the picture of the moment, and its
//! speaker the sound. The picture follows the sound heard, and with none,
//! where its player says it plays.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Instant;

use gpui::RenderImage;

use crate::buffer::Buffer;
use crate::decode::{Out, Picture, Skipped, Sound, Streams};
use crate::picture::Light;

/// How many pictures it holds, the one shown among them.
pub const MOST_PICTURES: usize = 30;
/// How much sound it holds ahead, in seconds.
pub const MOST_SOUND: f64 = 8.0;
/// How far the sound heard is from where its player says it plays before
/// the sound goes there, in seconds.
pub const RESYNC: f64 = 0.2;
/// How long sound behind where it plays is kept, in seconds, where no
/// speaker plays it.
const SOUND_BEHIND: f64 = 1.0;

/// A picture to draw, and where it plays.
#[derive(Clone)]
pub struct Frame {
    pub time: f64,
    /// The version of the stream it's of: none for a file.
    pub version: Option<usize>,
    pub width: u32,
    pub height: u32,
    pub image: Arc<RenderImage>,
    pub light: Light,
}

impl Frame {
    fn of(picture: Picture) -> Option<Self> {
        let Picture {
            time,
            version,
            width,
            height,
            bgra,
            light,
        } = picture;
        // gpui reads an image's bytes as BGRA, as they are.
        let buffer = image::RgbaImage::from_raw(width, height, bgra)?;
        let image = RenderImage::new(vec![image::Frame::new(buffer)]);
        Some(Self {
            time,
            version,
            width,
            height,
            image: Arc::new(image),
            light,
        })
    }
}

#[derive(Default)]
struct State {
    /// The seek what it holds is for.
    seeks: u64,
    pictures: VecDeque<Frame>,
    sounds: VecDeque<Sound>,
    /// The picture shown last since the seek.
    shown: Option<Frame>,
    /// Where the speaker plays from, while it plays.
    cursor: Option<f64>,
    /// The sound heard last: where it plays, and when.
    heard: Option<(f64, Instant)>,
    skipped: VecDeque<Skipped>,
    /// How many wait for room.
    waiting: usize,
    /// What's decoded.
    streams: Streams,
    /// How many pictures were let go of, never shown, as they came too
    /// late.
    dropped: u64,
}

/// What a device shows and plays.
pub struct Screen {
    state: Mutex<State>,
    room: Condvar,
    buffer: Arc<Buffer>,
}

impl Screen {
    /// For what plays from `buffer`.
    pub fn new(buffer: Arc<Buffer>) -> Arc<Self> {
        let screen = Arc::new(Self {
            state: Mutex::default(),
            room: Condvar::new(),
            buffer: Arc::clone(&buffer),
        });
        // A seek or a stop lets whoever waits for room go.
        let weak: Weak<Self> = Arc::downgrade(&screen);
        buffer.when_told(Box::new(move || {
            if let Some(screen) = weak.upgrade() {
                screen.wake();
            }
        }));
        screen
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wake(&self) {
        let _state = self.state();
        self.room.notify_all();
    }

    /// Whether what's decoded for `seeks` is to be let go: sought since, or
    /// stopped.
    fn left(&self, seeks: u64) -> bool {
        self.buffer.stopped() || self.buffer.sought().map_or(0, |sought| sought.seeks) != seeks
    }

    /// What's held is for the seek `seeks` from now: what's held before
    /// is let go, and the sound plays from where it's sought to.
    pub fn sought(&self, seeks: u64) {
        let mut state = self.state();
        if state.seeks == seeks {
            return;
        }
        state.seeks = seeks;
        state.pictures.clear();
        state.sounds.clear();
        state.shown = None;
        state.cursor = None;
        state.heard = None;
        self.room.notify_all();
    }

    /// Where decoding for `seeks` goes.
    pub fn out(&self, seeks: u64) -> impl Out + '_ {
        Decoded {
            screen: self,
            seeks,
        }
    }

    /// Put in `frame`, decoded for `seeks`, once there's room: whether to
    /// go on.
    fn put_picture(&self, seeks: u64, frame: Frame) -> bool {
        let mut state = self.state();
        loop {
            if self.left(seeks) || state.seeks != seeks {
                return false;
            }
            if state.pictures.len() < MOST_PICTURES {
                break;
            }
            state = self.wait_for_room(state);
        }
        state.pictures.push_back(frame);
        self.room.notify_all();
        true
    }

    /// Put in `sound`, decoded for `seeks`, once there's room: whether to
    /// go on.
    fn put_sound(&self, seeks: u64, sound: Sound) -> bool {
        let mut state = self.state();
        loop {
            if self.left(seeks) || state.seeks != seeks {
                return false;
            }
            if ahead(&state.sounds) < MOST_SOUND {
                break;
            }
            state = self.wait_for_room(state);
        }
        state.sounds.push_back(sound);
        self.room.notify_all();
        true
    }

    /// Wait till room is made, or a seek or a stop comes.
    fn wait_for_room<'a>(&self, mut state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        state.waiting += 1;
        if cfg!(test) {
            // For whoever waits to see it wait.
            self.room.notify_all();
        }
        let mut state = self
            .room
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner);
        state.waiting -= 1;
        state
    }

    /// How many pictures and sounds it holds.
    #[cfg(test)]
    pub fn held(&self) -> (usize, usize) {
        let state = self.state();
        (state.pictures.len(), state.sounds.len())
    }

    /// Wait till a put waits for room, or puts more than it holds: how
    /// many pictures and sounds it holds then.
    #[cfg(test)]
    pub fn when_one_waits(&self) -> (usize, usize) {
        let mut state = self.state();
        loop {
            let over = state.pictures.len() > MOST_PICTURES || ahead(&state.sounds) > MOST_SOUND;
            if state.waiting > 0 || over {
                return (state.pictures.len(), state.sounds.len());
            }
            state = self
                .room
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Wait till pictures and sound decoded for `seeks` are held: whether
    /// they are, not stopped first.
    #[cfg(test)]
    pub fn wait_held(&self, seeks: u64) -> bool {
        let mut state = self.state();
        loop {
            if self.buffer.stopped() {
                return false;
            }
            if state.seeks == seeks && !state.pictures.is_empty() && !state.sounds.is_empty() {
                return true;
            }
            state = self
                .room
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// The cues' WebVTT that came.
    pub fn cues(&self) -> Vec<Arc<str>> {
        self.buffer.cues()
    }

    /// The segments skipped, as the decoder lists them.
    pub fn set_skipped(&self, skipped: &VecDeque<Skipped>) {
        let mut state = self.state();
        if state.skipped != *skipped {
            state.skipped.clone_from(skipped);
        }
    }

    pub fn skipped(&self) -> VecDeque<Skipped> {
        self.state().skipped.clone()
    }

    pub fn set_streams(&self, streams: Streams) {
        self.state().streams = streams;
    }

    /// What's decoded.
    pub fn streams(&self) -> Streams {
        self.state().streams.clone()
    }

    /// How many pictures were let go of, never shown, as they came too
    /// late.
    pub fn dropped(&self) -> u64 {
        self.state().dropped
    }

    /// The version of the stream the picture shown is of.
    pub fn playing(&self) -> Option<usize> {
        self.state().shown.as_ref().and_then(|shown| shown.version)
    }

    /// Where it plays at `now`: as the sound heard says, played on at
    /// `rate`, else at `position`, as its player says.
    pub fn clock(&self, now: Instant, position: f64, rate: f64) -> f64 {
        let state = self.state();
        match state.heard {
            Some((time, at)) => time + now.saturating_duration_since(at).as_secs_f64() * rate,
            None => position,
        }
    }

    /// Play the sound from `position`, where its player says it plays, if
    /// `playing`, else play none. Sound that strays from it goes there.
    pub fn follow(&self, now: Instant, position: f64, playing: bool) {
        let mut state = self.state();
        if !playing {
            state.cursor = None;
            state.heard = None;
            return;
        }
        let strays = state.heard.is_some_and(|(time, at)| {
            (time + now.saturating_duration_since(at).as_secs_f64() - position).abs() > RESYNC
        });
        if state.cursor.is_none() || strays {
            state.cursor = Some(position);
            state.heard = None;
        }
    }

    /// The picture to show at `clock`: the last at or before it, or the
    /// first since a seek, till then. `None` while there's none since a
    /// seek. Sound far behind is let go of.
    pub fn picture_at(&self, clock: f64) -> Option<Frame> {
        let mut state = self.state();
        let mut took = false;
        while state.pictures.len() >= 2 && state.pictures[1].time <= clock {
            let gone = state.pictures.pop_front().map(|gone| gone.time);
            if state.shown.as_ref().map(|shown| shown.time) != gone {
                state.dropped += 1;
            }
            took = true;
        }
        if let Some(front) = state.pictures.front()
            && (front.time <= clock || state.shown.is_none())
        {
            let front = front.clone();
            state.shown = Some(front);
        }
        if state.cursor.is_none() {
            while state
                .sounds
                .front()
                .is_some_and(|sound| sound.end() < clock - SOUND_BEHIND)
            {
                state.sounds.pop_front();
                took = true;
            }
        }
        if took {
            self.room.notify_all();
        }
        state.shown.clone()
    }

    /// Fill `out`, interleaved stereo at `rate`, with the sound from where
    /// it plays, heard `latency` seconds on from `now`: silence where it
    /// plays none. The sound ahead runs out, and it waits for more.
    pub fn fill(&self, out: &mut [f32], rate: u32, latency: f64, now: Instant) {
        out.fill(0.0);
        let mut state = self.state();
        let Some(mut cursor) = state.cursor else {
            return;
        };
        let step = 1.0 / f64::from(rate);
        let frames = out.len() / 2;
        let mut at = 0;
        let mut took = false;
        while at < frames {
            let Some(sound) = state.sounds.front() else {
                break;
            };
            if sound.end() <= cursor + step / 2.0 || sound.rate != rate {
                state.sounds.pop_front();
                took = true;
                continue;
            }
            if sound.time > cursor + step {
                // A gap: silence till the sound.
                let gap = (((sound.time - cursor) / step).round() as usize).min(frames - at);
                at += gap;
                cursor += gap as f64 * step;
                continue;
            }
            let from =
                (((cursor - sound.time) / step).round().max(0.0) as usize).min(sound.frames());
            let count = (sound.frames() - from).min(frames - at);
            out[at * 2..(at + count) * 2]
                .copy_from_slice(&sound.samples[from * 2..(from + count) * 2]);
            at += count;
            cursor += count as f64 * step;
            if from + count >= sound.frames() {
                state.sounds.pop_front();
                took = true;
            }
        }
        if at == 0 {
            // None to play: what's heard is where its player says.
            state.heard = None;
            return;
        }
        let start = state.cursor.unwrap_or(cursor);
        state.cursor = Some(cursor);
        state.heard = Some((start - latency, now));
        if took {
            self.room.notify_all();
        }
    }
}

/// How much sound `sounds` hold, in seconds.
fn ahead(sounds: &VecDeque<Sound>) -> f64 {
    match (sounds.front(), sounds.back()) {
        (Some(first), Some(last)) => last.end() - first.time,
        _ => 0.0,
    }
}

/// Where decoding for a seek goes: into its screen.
struct Decoded<'a> {
    screen: &'a Screen,
    seeks: u64,
}

impl Out for Decoded<'_> {
    fn picture(&mut self, picture: Picture) -> bool {
        match Frame::of(picture) {
            Some(frame) => self.screen.put_picture(self.seeks, frame),
            None => true,
        }
    }

    fn sound(&mut self, sound: Sound) -> bool {
        self.screen.put_sound(self.seeks, sound)
    }

    fn streams(&mut self, streams: Streams) {
        self.screen.set_streams(streams);
    }
}

#[cfg(test)]
#[path = "tests/screen.rs"]
mod tests;
