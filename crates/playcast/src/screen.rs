//! The decoded pictures and sound that a device shows and plays.
//!
//! The screen holds a short time of pictures and sound ahead of the playback
//! position. The decoder thread adds them, and waits while the screen is full.
//! The window takes the picture for the current time, and the speaker takes
//! the sound.
//!
//! The picture follows the sound that the speaker plays. Without sound, it
//! follows the position of the player. The player moves the screen forward
//! even if the window does not draw, for example because another window covers
//! it.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Instant;

use gpui::RenderImage;

use crate::buffer::Buffer;
use crate::decode::{Out, Picture, Skipped, Sound, Streams};
use crate::loader::Moving;
use crate::picture::Light;

/// The largest number of pictures that the screen holds, including the one
/// that it shows.
pub const MAX_PICTURES: usize = 30;
/// The sound that the screen holds ahead before the decoder must wait, in
/// seconds.
pub const MAX_SOUND_SECONDS: f64 = 8.0;
/// The largest difference between the sound and the position of the player, in
/// seconds. After a larger difference, the sound jumps to the position of the
/// player.
pub const RESYNC: f64 = 0.2;
/// The largest gap or overlap between two pieces of sound that still play as
/// one, in seconds.
///
/// The timestamps of some files are rounded, for example to a millisecond in
/// Matroska.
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

/// A picture that is ready to draw.
#[derive(Clone)]
pub struct Frame {
    /// The time at which the picture plays, in seconds.
    pub time: f64,
    /// The index of the version that the picture comes from, or `None` for a
    /// file.
    pub version: Option<usize>,
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// The image for gpui.
    pub image: Arc<RenderImage>,
    /// The dynamic range of the video.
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

/// The pictures and the sound of one player.
pub struct Screen {
    state: Mutex<State>,
    room: Condvar,
    buffer: Arc<Buffer>,
}

impl Screen {
    /// Creates an empty screen for the media in `buffer`.
    pub fn new(buffer: Arc<Buffer>) -> Arc<Self> {
        let screen = Arc::new(Self {
            state: Mutex::default(),
            room: Condvar::new(),
            buffer: Arc::clone(&buffer),
        });
        // A seek or a stop lets whoever waits for room go.
        let weak: Weak<Self> = Arc::downgrade(&screen);
        buffer.on_change(Box::new(move || {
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

    /// Prepares the screen for the seek with the count `seeks`.
    ///
    /// This removes all pictures and sound from before the seek. The sound
    /// then continues at the new position. The call has no effect if the
    /// screen is already prepared for this seek.
    pub fn reset_for_seek(&self, seeks: u64) {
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

    /// Returns the output for a decoder that works for the seek count `seeks`.
    ///
    /// The output stops the decoder after a newer seek or a stop.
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
            if state.pictures.len() < MAX_PICTURES {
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
            if ahead(&state.sounds) < MAX_SOUND_SECONDS {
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
            self.buffer.set_decoded_to(seeks, time);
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

    /// Returns the number of pictures and the number of sound pieces that the
    /// screen holds.
    #[cfg(test)]
    pub fn held(&self) -> (usize, usize) {
        let state = self.state();
        (state.pictures.len(), state.sounds.len())
    }

    /// Waits until the decoder waits because the screen is full.
    ///
    /// Also returns if the screen holds more than its limits allow. The result
    /// is the number of pictures and the number of sound pieces.
    #[cfg(test)]
    pub fn wait_until_full(&self) -> (usize, usize) {
        let mut state = self.state();
        loop {
            let over =
                state.pictures.len() > MAX_PICTURES || ahead(&state.sounds) > MAX_SOUND_SECONDS;
            if state.waiting > 0 || over {
                return (state.pictures.len(), state.sounds.len());
            }
            state = self
                .room
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Waits until pictures and sound are decoded up to `time`, in seconds.
    ///
    /// Returns `false` if the screen is full before that.
    #[cfg(test)]
    pub fn wait_decoded_to(&self, time: f64) -> bool {
        let mut state = self.state();
        loop {
            let pictures = (state.pictures.back()).is_some_and(|last| last.time >= time);
            if pictures && (state.sounds.back()).is_some_and(|last| last.end() >= time) {
                return true;
            }
            if state.waiting > 0 && state.pictures.len() >= MAX_PICTURES {
                return false;
            }
            state = self
                .room
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Waits until the screen holds pictures and sound for the seek count
    /// `seeks`. Returns `false` if the buffer is stopped.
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

    /// Returns the WebVTT texts of the fetched subtitle segments.
    pub fn cues(&self) -> Vec<Arc<str>> {
        self.buffer.cues()
    }

    /// Sets the list of segments that the decoder skipped.
    pub fn set_skipped(&self, skipped: &VecDeque<Skipped>) {
        let mut state = self.state();
        if state.skipped != *skipped {
            state.skipped.clone_from(skipped);
        }
    }

    /// Returns the segments that the decoder skipped, with the latest first.
    pub fn skipped(&self) -> VecDeque<Skipped> {
        self.state().skipped.clone()
    }

    /// Sets the description of the decoded streams.
    pub fn set_streams(&self, streams: Streams) {
        self.state().streams = streams;
    }

    /// Returns the description of the decoded streams.
    pub fn streams(&self) -> Streams {
        self.state().streams.clone()
    }

    /// Returns the number of pictures that were never shown because they came
    /// too late.
    pub fn dropped(&self) -> u64 {
        self.state().dropped
    }

    /// Returns the index of the version that the shown picture comes from.
    /// Returns `None` for a file, or if no picture is shown.
    pub fn playing(&self) -> Option<usize> {
        self.state().shown.as_ref().and_then(|shown| shown.version)
    }

    /// Moves the screen forward to the position of the player at `now`.
    ///
    /// `moving` is the playback position of the player from `now` on. The
    /// pictures and the sound before that position are removed, even if no
    /// window shows them.
    pub fn go_on(&self, now: Instant, moving: Moving) {
        let mut state = self.state();
        state.moving = Some(moving);
        let clock = state.clock(now);
        let drawing = state.drawn.is_some_and(|drawn| clock - drawn < DRAWN);
        if state.let_go(clock, drawing) {
            self.room.notify_all();
        }
    }

    /// Returns the playback position at `now`, in seconds.
    ///
    /// This is the position of the sound that the speaker plays, or the
    /// position of the player if there is no sound.
    pub fn clock(&self, now: Instant) -> f64 {
        self.state().clock(now)
    }

    /// Takes the picture to show at the position `clock`, in seconds.
    ///
    /// This is the last picture at or before `clock`. Directly after a seek,
    /// it is the first picture. Returns `None` if no picture arrived since the
    /// seek. Older pictures and sound are removed.
    pub fn advance_to(&self, clock: f64) -> Option<Frame> {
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

    /// Fills `out` with the sound from the current position.
    ///
    /// `out` is stereo with the left and the right channel in turn, at the
    /// sample rate `rate` in Hz. The listener hears it `latency` seconds after
    /// `now`. If there is no sound to play, that part of `out` is silence.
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
