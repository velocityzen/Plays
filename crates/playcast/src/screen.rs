//! What a device shows and plays of what it decoded: the pictures and the
//! sound ahead of where it plays. Its decoder's thread puts them in, and
//! waits for room; its window takes the picture of the moment, and its
//! speaker the sound. The picture follows the sound heard, and with none,
//! where its player says it plays. Its player has it go on, whether its
//! window draws or not: a window that's covered doesn't.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Instant;

use gpui::RenderImage;

use crate::buffer::Buffer;
use crate::decode::{Out, Picture, Skipped, Sound, Streams};
use crate::loader::Moving;
use crate::picture::Light;

/// How many pictures it holds, the one shown among them.
pub const MOST_PICTURES: usize = 30;
/// How much sound it holds ahead, in seconds.
pub const MOST_SOUND: f64 = 8.0;
/// How far the sound heard is from where its player says it plays before
/// the sound goes there, in seconds.
pub const RESYNC: f64 = 0.2;
/// How far apart, or over each other, sound's times put it and the sound
/// before it, in seconds, for it to follow on from that: some files round
/// their times, Matroska's to a millisecond.
pub const JOINED: f64 = 0.005;
/// How long after a picture was last taken, in seconds, its window is
/// taken to draw still: what's let go of later isn't dropped, as no window
/// shows it.
const DRAWN: f64 = 0.2;
/// How much sound it holds ahead, in seconds, to play with no picture yet:
/// the one picture of a song's cover isn't there past its start.
const SOUND_ALONE: f64 = 1.0;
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

/// Sound a speaker plays: where it plays, heard `latency` seconds on from
/// `at`.
#[derive(Clone, Copy)]
struct Heard {
    time: f64,
    at: Instant,
    latency: f64,
}

#[derive(Default)]
struct State {
    /// The seek what it holds is for.
    seeks: u64,
    pictures: VecDeque<Frame>,
    sounds: VecDeque<Sound>,
    /// The picture shown last since the seek.
    shown: Option<Frame>,
    /// Where its player says it plays.
    moving: Option<Moving>,
    /// Where it played as its window last took a picture.
    drawn: Option<f64>,
    /// Where the speaker plays from, while it plays, and how many frames of
    /// the first sound held it played.
    cursor: Option<f64>,
    within: usize,
    /// The sound played last.
    heard: Option<Heard>,
    skipped: VecDeque<Skipped>,
    /// How many wait for room.
    waiting: usize,
    /// What's decoded.
    streams: Streams,
    /// How many pictures were let go of, never shown, as they came too
    /// late.
    dropped: u64,
}

impl State {
    /// Where its player says it plays at `now`, and how fast it goes on.
    fn moving(&self, now: Instant) -> (f64, f64) {
        self.moving
            .map_or((0.0, 0.0), |it| (it.position(now), it.rate()))
    }

    /// Where it plays at `now`: as the sound heard says, else as its player
    /// says.
    fn clock(&self, now: Instant) -> f64 {
        match (self.moving(now), self.heard) {
            ((_, rate), Some(heard)) if rate > 0.0 => {
                let since = now.saturating_duration_since(heard.at).as_secs_f64();
                heard.time - heard.latency + since * rate
            }
            ((position, _), _) => position,
        }
    }

    /// Play the sound from where its player says it plays, or none where it
    /// doesn't. Sound that strays from it goes there: not by how late it's
    /// heard, as it's always that late.
    fn follow(&mut self, now: Instant) {
        let (position, rate) = self.moving(now);
        if rate <= 0.0 {
            self.play_from(None);
            return;
        }
        let strays = self.heard.is_none_or(|heard| {
            let since = now.saturating_duration_since(heard.at).as_secs_f64();
            (heard.time + since - position).abs() > RESYNC
        });
        if strays {
            self.play_from(Some(position));
        }
    }

    fn play_from(&mut self, cursor: Option<f64>) {
        self.cursor = cursor;
        self.within = 0;
        self.heard = None;
    }

    /// Let go of what's before `clock`: the pictures before the one of that
    /// moment, and sound far behind that no speaker plays. Whether it did.
    fn let_go(&mut self, clock: f64, drawing: bool) -> bool {
        let mut took = false;
        while self.pictures.len() >= 2 && self.pictures[1].time <= clock {
            let gone = self.pictures.pop_front().map(|gone| gone.time);
            if drawing && self.shown.as_ref().map(|shown| shown.time) != gone {
                self.dropped += 1;
            }
            took = true;
        }
        while self.cursor.is_none()
            && (self.sounds.front()).is_some_and(|sound| sound.end() < clock - SOUND_BEHIND)
        {
            self.sounds.pop_front();
            took = true;
        }
        took
    }

    /// Whether what's decoded for its seek is enough to play from: a
    /// picture, where there are any.
    fn playable(&self) -> bool {
        self.streams.video.is_none()
            || self.shown.is_some()
            || !self.pictures.is_empty()
            || ahead(&self.sounds) >= SOUND_ALONE
    }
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
        state.drawn = None;
        state.play_from(None);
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
        let time = frame.time;
        state.pictures.push_back(frame);
        self.gave(state, seeks, time);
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
        let time = sound.end();
        state.sounds.push_back(sound);
        self.gave(state, seeks, time);
        true
    }

    /// What's decoded for `seeks` came, to `time`: it's told once it's
    /// enough to play from.
    fn gave(&self, state: MutexGuard<'_, State>, seeks: u64, time: f64) {
        let playable = state.playable();
        // Whoever's told looks here.
        drop(state);
        self.room.notify_all();
        if playable {
            self.buffer.gave(seeks, time);
        }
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

    /// Once pictures and sound are decoded to `time`: false where decoding
    /// waits for room short of it, as nothing lets go of what's behind.
    #[cfg(test)]
    pub fn decodes_to(&self, time: f64) -> bool {
        let mut state = self.state();
        loop {
            let pictures = (state.pictures.back()).is_some_and(|last| last.time >= time);
            if pictures && (state.sounds.back()).is_some_and(|last| last.end() >= time) {
                return true;
            }
            if state.waiting > 0 && state.pictures.len() >= MOST_PICTURES {
                return false;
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

    /// Its player says it plays as `moving` goes, from `now` on. What's
    /// behind that is let go of, though no window shows it.
    pub fn go_on(&self, now: Instant, moving: Moving) {
        let mut state = self.state();
        state.moving = Some(moving);
        let clock = state.clock(now);
        let drawing = state.drawn.is_some_and(|drawn| clock - drawn < DRAWN);
        if state.let_go(clock, drawing) {
            self.room.notify_all();
        }
    }

    /// Where it plays at `now`: as the sound heard says, else as its player
    /// says.
    pub fn clock(&self, now: Instant) -> f64 {
        self.state().clock(now)
    }

    /// The picture to show at `clock`: the last at or before it, or the
    /// first since a seek, till then. `None` while there's none since a
    /// seek. Sound far behind is let go of.
    pub fn picture_at(&self, clock: f64) -> Option<Frame> {
        let mut state = self.state();
        let took = state.let_go(clock, true);
        state.drawn = Some(clock);
        if let Some(front) = state.pictures.front()
            && (front.time <= clock || state.shown.is_none())
        {
            let front = front.clone();
            state.shown = Some(front);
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
        state.follow(now);
        let Some(mut cursor) = state.cursor else {
            return;
        };
        let step = 1.0 / f64::from(rate);
        let frames = out.len() / 2;
        let mut at = 0;
        let mut took = false;
        while at < frames {
            let within = state.within;
            let Some(sound) = state.sounds.front() else {
                break;
            };
            let behind = sound.end() <= cursor + step / 2.0;
            if sound.rate != rate || (within == 0 && behind) {
                state.sounds.pop_front();
                took = true;
                continue;
            }
            let apart = sound.time - cursor;
            if within == 0 && apart > JOINED {
                // A gap: silence till the sound.
                let gap = ((apart / step).round() as usize).min(frames - at);
                at += gap;
                cursor += gap as f64 * step;
                continue;
            }
            let from = if within > 0 {
                within
            } else if apart < -JOINED {
                ((-apart / step).round() as usize).min(sound.frames())
            } else {
                // It follows on: all of it plays, at its own time.
                cursor = sound.time;
                0
            };
            let count = (sound.frames() - from).min(frames - at);
            out[at * 2..(at + count) * 2]
                .copy_from_slice(&sound.samples[from * 2..(from + count) * 2]);
            at += count;
            cursor += count as f64 * step;
            state.within = from + count;
            if state.sounds[0].frames() <= state.within {
                state.sounds.pop_front();
                state.within = 0;
                took = true;
            }
        }
        if took {
            self.room.notify_all();
        }
        if at == 0 {
            // None to play: what's heard is where its player says.
            state.heard = None;
            return;
        }
        state.cursor = Some(cursor);
        state.heard = Some(Heard {
            time: cursor - at as f64 * step,
            at: now,
            latency,
        });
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
