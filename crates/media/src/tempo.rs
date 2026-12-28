//! The change of the playback speed of sound without a change of its pitch.
//!
//! The method is WSOLA (waveform similarity overlap-add). It takes short
//! windows of the sound at the distance that the speed requires. It moves each
//! window a little to the place where it continues the window before it best,
//! and then blends the two.
//!
//! [`Stretch`] runs in the mixer on the real-time thread of the audio output.
//! It allocates memory only when it is created.

use super::audio::SOURCE_CHANNELS;

/// The lowest playback speed.
pub const MIN_SPEED: f64 = 0.25;
/// The highest playback speed.
pub const MAX_SPEED: f64 = 4.0;

/// The speeds to offer to the user, from the lowest to the highest.
/// [`next_speed`] goes through them.
pub const SPEEDS: [f64; 10] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 3.0, 4.0];

/// The largest difference between two speeds that count as the same.
pub const SAME_SPEED: f64 = 1e-6;

/// How long each window is, in seconds.
const WINDOW_SECONDS: f64 = 0.04;
/// How far either way from where the speed says a window may be taken,
/// in seconds.
const SEARCH_SECONDS: f64 = 0.01;
/// Every how many frames the first, rough search looks, and compares.
const ROUGH: usize = 4;

/// A buffer that takes sound at one speed and returns it at another.
///
/// To use it, repeat these steps:
///
/// 1. Give it as many frames as [`wants`](Self::wants) returns, with
///    [`feed`](Self::feed).
/// 2. Call [`step`](Self::step) with the speed.
/// 3. Play the sound that [`ready`](Self::ready) returns, and report it with
///    [`take`](Self::take).
///
/// Call [`finish`](Self::finish) when no more sound comes. A frame is one
/// sample for each of the two channels.
pub struct Stretch {
    rate: u32,
    /// Frames in a window; even.
    window: usize,
    /// Frames between windows heard: half a window.
    hop: usize,
    /// Frames either way a window may be taken from.
    search: usize,
    /// How each window fades in and out, a frame each; any two half a
    /// window apart add up to one.
    fade: Vec<f32>,
    /// The sound fed in and still needed, interleaved stereo; room for
    /// `capacity` frames.
    input: Vec<f32>,
    /// Frames in `input`.
    held: usize,
    /// Media time of the first frame in `input`.
    input_pts: f64,
    /// Where the next window is due from, in frames into `input`.
    next: f64,
    /// Where the sound goes on from the last window taken, in frames into
    /// `input`, which the next is matched against; none for the first.
    after: Option<usize>,
    /// The windows faded together; its first half is heard next.
    sum: Vec<f32>,
    /// Frames of `sum`'s first half ready to be heard, and how many are.
    ready: usize,
    taken: usize,
    /// Media time of the first frame ready, and how fast what's ready plays.
    ready_pts: f64,
    ready_speed: f64,
    /// Media time where the sound fed in ends, once nothing more is coming:
    /// it's fed silence after it, and lets go of everything once the next
    /// window is due from there.
    end: Option<f64>,
}

impl Stretch {
    /// Creates a buffer for sound with this sample rate in Hz. It allocates
    /// all the memory that it needs for any speed.
    pub fn new(rate: u32) -> Self {
        let window = ((f64::from(rate) * WINDOW_SECONDS) as usize / 2 * 2).max(2 * ROUGH);
        let hop = window / 2;
        let search = (f64::from(rate) * SEARCH_SECONDS) as usize;
        let fade = (0..window)
            .map(|i| {
                let phase = std::f64::consts::TAU * i as f64 / window as f64;
                (0.5 - 0.5 * phase.cos()) as f32
            })
            .collect();
        let capacity = 2 * search + (MAX_SPEED.ceil() as usize + 1) * hop + window + 2;
        Self {
            rate,
            window,
            hop,
            search,
            fade,
            input: vec![0.0; capacity * SOURCE_CHANNELS],
            held: 0,
            input_pts: 0.0,
            next: 0.0,
            after: None,
            sum: vec![0.0; window * SOURCE_CHANNELS],
            ready: 0,
            taken: 0,
            ready_pts: 0.0,
            ready_speed: 1.0,
            end: None,
        }
    }

    /// Returns `true` if the buffer contains sound.
    ///
    /// While this is `true`, play all sound through the buffer, also at normal
    /// speed. Otherwise the sound in the buffer is lost.
    pub fn is_active(&self) -> bool {
        self.held > 0 || self.ready > self.taken
    }

    /// Removes all sound from the buffer, for example after a seek.
    pub fn reset(&mut self) {
        self.held = 0;
        self.next = 0.0;
        self.after = None;
        self.sum.fill(0.0);
        self.ready = 0;
        self.taken = 0;
        self.end = None;
    }

    /// Returns `true` after [`finish`](Self::finish), until the buffer has
    /// played its sound to the end.
    pub fn is_finishing(&self) -> bool {
        self.end.is_some()
    }

    /// Marks the end of the sound.
    ///
    /// The buffer then plays the sound that it contains to the end, and
    /// accepts no more. This does nothing if the buffer is empty.
    pub fn finish(&mut self) {
        if self.held > 0 && self.end.is_none() {
            self.end = Some(self.input_pts + self.held as f64 / f64::from(self.rate));
        }
    }

    /// Returns the length of the sound in the buffer that is not yet played,
    /// in seconds of the media.
    ///
    /// If `all` is `true`, this is the length to the end of the sound. Use it
    /// when no more sound comes. Otherwise it is only the part that the buffer
    /// can play without more input.
    pub fn queued(&self, all: bool) -> f64 {
        let Some(at) = self.read_pts() else {
            return 0.0;
        };
        let rate = f64::from(self.rate);
        let ready = (self.ready - self.taken) as f64 * self.ready_speed / rate;
        if all {
            let end = self.end.unwrap_or(self.input_pts + self.held as f64 / rate);
            (end - at).max(ready)
        } else if self.wants() == 0 {
            ready + self.hop as f64 * self.ready_speed / rate
        } else {
            ready
        }
    }

    /// Returns the number of frames that the buffer needs before the next
    /// [`step`](Self::step).
    pub fn wants(&self) -> usize {
        self.needed().saturating_sub(self.held)
    }

    fn needed(&self) -> usize {
        let nominal = self.next.round() as usize;
        let last = nominal + self.search + self.window;
        self.after.map_or(last, |after| last.max(after + self.hop))
    }

    /// Adds interleaved stereo samples to the buffer, and returns the number
    /// of frames that it took.
    ///
    /// It takes at most as many frames as it [`wants`](Self::wants), and none
    /// after [`finish`](Self::finish). The samples must continue the sound
    /// that is already in the buffer. `pts` is their time in the media, in
    /// seconds. The buffer uses it only if it is empty.
    pub fn feed(&mut self, pts: f64, frames: &[f32]) -> usize {
        if self.end.is_some() {
            return 0;
        }
        if self.held == 0 {
            self.input_pts = pts;
        }
        let room = self.input.len() / SOURCE_CHANNELS - self.held;
        let count = (frames.len() / SOURCE_CHANNELS).min(self.wants()).min(room);
        let at = self.held * SOURCE_CHANNELS;
        self.input[at..at + count * SOURCE_CHANNELS]
            .copy_from_slice(&frames[..count * SOURCE_CHANNELS]);
        self.held += count;
        count
    }

    /// Returns the sound that is ready to play, as interleaved stereo samples.
    pub fn ready(&self) -> &[f32] {
        &self.sum[self.taken * SOURCE_CHANNELS..self.ready * SOURCE_CHANNELS]
    }

    /// Returns the speed of the sound that is ready to play.
    pub fn ready_speed(&self) -> f64 {
        self.ready_speed
    }

    /// Returns how long the sound of one [`step`](Self::step) is heard, in
    /// seconds.
    pub fn step_seconds(&self) -> f64 {
        self.hop as f64 / f64::from(self.rate)
    }

    /// Marks this number of [`ready`](Self::ready) frames as played.
    pub fn take(&mut self, frames: usize) {
        self.taken = self.taken.saturating_add(frames).min(self.ready);
    }

    /// Returns the time in the media of the next frame to play, in seconds.
    /// Returns `None` if the buffer is empty or has played all of its sound.
    pub fn read_pts(&self) -> Option<f64> {
        if self.taken < self.ready {
            let heard = self.taken as f64 * self.ready_speed / f64::from(self.rate);
            Some(self.ready_pts + heard)
        } else if self.held > 0 {
            Some(self.next_pts()).filter(|&next| self.end.is_none_or(|end| next < end))
        } else {
            None
        }
    }

    /// Media time the next window is due from.
    fn next_pts(&self) -> f64 {
        self.input_pts + self.next / f64::from(self.rate)
    }

    /// Makes the next part of the sound [`ready`](Self::ready) at `speed`, and
    /// returns `true` if it did.
    ///
    /// Returns `false` if frames are still ready, or if the buffer needs more
    /// input. Also returns `false` at the end of a finished sound, and then
    /// clears the buffer. The speed is limited to the range from [`MIN_SPEED`]
    /// to [`MAX_SPEED`].
    pub fn step(&mut self, speed: f64) -> bool {
        if self.taken < self.ready {
            return false;
        }
        if let Some(end) = self.end {
            if self.next_pts() >= end {
                self.reset();
                return false;
            }
            // Silence after the sound, up to what it wants.
            let room = self.input.len() / SOURCE_CHANNELS - self.held;
            let count = self.wants().min(room);
            let at = self.held * SOURCE_CHANNELS;
            self.input[at..at + count * SOURCE_CHANNELS].fill(0.0);
            self.held += count;
        }
        if self.wants() > 0 {
            return false;
        }
        let speed = speed.clamp(MIN_SPEED, MAX_SPEED);
        if self.ready > 0 {
            // Its first half was heard: the second is the first now.
            let half = self.hop * SOURCE_CHANNELS;
            self.sum.copy_within(half.., 0);
            self.sum[half..].fill(0.0);
        }
        let nominal = self.next.round() as usize;
        let from = match self.after {
            // At its own speed, where it goes on is the window, if that's
            // near where it's due: nothing changes. Just slower or faster,
            // it's searched for near where the speed got it to.
            Some(after) if speed == 1.0 && after.abs_diff(nominal) <= self.search => {
                self.next = after as f64;
                after
            }
            Some(after) => self.best(after, nominal),
            None => nominal,
        };
        // The first window has none before it to fade out of: its first
        // half is heard as it is, not faded in from silence.
        let first = self.after.is_none();
        let window = &self.input[from * SOURCE_CHANNELS..(from + self.window) * SOURCE_CHANNELS];
        let (frames, _) = window.as_chunks::<SOURCE_CHANNELS>();
        let (sums, _) = self.sum.as_chunks_mut::<SOURCE_CHANNELS>();
        for (at, ((sum, frame), fade)) in sums.iter_mut().zip(frames).zip(&self.fade).enumerate() {
            let fade = if first && at < self.hop { 1.0 } else { *fade };
            for (s, x) in sum.iter_mut().zip(frame) {
                *s += x * fade;
            }
        }
        self.ready_pts = self.next_pts();
        self.ready_speed = speed;
        self.ready = self.hop;
        self.taken = 0;
        self.after = Some(from + self.hop);
        self.next += self.hop as f64 * speed;
        self.let_go();
        true
    }

    /// Where near `nominal`, a search either way, the window that goes on
    /// best from the sound at `after` starts: roughly first, then exactly
    /// around that.
    fn best(&self, after: usize, nominal: usize) -> usize {
        let low = nominal.saturating_sub(self.search);
        let high = nominal + self.search;
        let rough = self
            .likest(after, (low..=high).step_by(ROUGH), ROUGH)
            .unwrap_or(nominal);
        let near = rough.saturating_sub(ROUGH - 1).max(low)..=(rough + ROUGH - 1).min(high);
        self.likest(after, near, 1).unwrap_or(rough)
    }

    /// The one of `places` most like the half window at `after`, by every
    /// `every` frames: of those as much, the last.
    fn likest(
        &self,
        after: usize,
        places: impl Iterator<Item = usize>,
        every: usize,
    ) -> Option<usize> {
        places
            .map(|at| (at, self.likeness(after, at, every)))
            .max_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(at, _)| at)
    }

    /// How alike the half windows at `a` and `b` sound, both channels as
    /// one, every `every` frames.
    fn likeness(&self, a: usize, b: usize, every: usize) -> f32 {
        #[cfg(test)]
        COMPARED.with(|compared| compared.set(compared.get() + 1));
        let (frames, _) = self.input[..self.held * SOURCE_CHANNELS].as_chunks::<SOURCE_CHANNELS>();
        frames[a..a + self.hop]
            .iter()
            .step_by(every)
            .zip(frames[b..b + self.hop].iter().step_by(every))
            .map(|(x, y)| (x[0] + x[1]) * (y[0] + y[1]))
            .sum()
    }

    /// Let go of the sound before what the next window may need.
    fn let_go(&mut self) {
        let searched = (self.next.floor() as usize).saturating_sub(self.search);
        let gone = self.after.map_or(searched, |after| after.min(searched));
        if gone == 0 {
            return;
        }
        let gone = gone.min(self.held);
        self.input
            .copy_within(gone * SOURCE_CHANNELS..self.held * SOURCE_CHANNELS, 0);
        self.held -= gone;
        self.next -= gone as f64;
        self.after = self.after.map(|after| after - gone);
        self.input_pts += gone as f64 / f64::from(self.rate);
    }
}

#[cfg(test)]
thread_local! {
    /// How many half windows were compared.
    static COMPARED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Returns the next higher speed in [`SPEEDS`] if `faster` is `true`,
/// otherwise the next lower one.
///
/// After the last speed in that direction, it returns [`MAX_SPEED`] or
/// [`MIN_SPEED`].
pub fn next_speed(speed: f64, faster: bool) -> f64 {
    if faster {
        SPEEDS
            .into_iter()
            .find(|&each| each > speed + SAME_SPEED)
            .unwrap_or(MAX_SPEED)
    } else {
        SPEEDS
            .into_iter()
            .rev()
            .find(|&each| each < speed - SAME_SPEED)
            .unwrap_or(MIN_SPEED)
    }
}

/// Returns a speed as text to show to the user, such as `1×`, `1.5×` or
/// `0.25×`. It has at most two decimals.
pub fn speed_text(speed: f64) -> String {
    let rounded = (speed * 100.0).round() / 100.0;
    format!("{rounded}×")
}

#[cfg(test)]
#[path = "tests/tempo.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/tempo_properties.rs"]
mod properties;

#[cfg(test)]
#[path = "tests/tempo_samples.rs"]
mod samples;
