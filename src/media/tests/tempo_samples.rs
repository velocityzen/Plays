//! A speed change heard through a player and its mixer, on real music put
//! in `ignore/`, mixed a buffer at a time as an output asks for it, each
//! heard as long after the one before as that lasts: the sound never goes
//! quiet, and the clock moves at the speed before and after.

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::media::audio::Mixer;
use crate::media::clock::Time;
use crate::media::player::{Player, PlayerOptions};
use crate::media::source::Source;
use crate::media::tests::options;
use crate::time::Seconds;

/// A song whose sound is steady from `STEADY` s and from `STEADY_TOO` s
/// on, for a few seconds: no millisecond of it there quiet, as `QUIET`
/// has it, but for one now and then.
const SONG: &str = "01 Рэп больше не кал.m4a";
const STEADY: f64 = 147.0;
const STEADY_TOO: f64 = 154.0;

const RATE: u32 = 48_000;
/// Frames the mixer is asked for at once, as an output's buffer.
const BUFFER: usize = 256;
/// Sound queued before a buffer is mixed, while it plays, in seconds: more
/// than the stretch takes for a buffer at 4×, less than the decoder queues
/// ahead.
const QUEUED: f64 = 0.25;
/// The most sound mixed waiting to hear some, in seconds.
const HEARD_WITHIN: f64 = 5.0;
/// A piece of what's heard, looked at for being quiet: a millisecond.
const PIECE: usize = 48;
/// A piece is quiet under this part of the song's loudness there.
const QUIET: f32 = 0.1;
/// The longest a change may go quiet, in milliseconds: as long as the song
/// itself does here, no more. A window faded in from silence goes quiet 4
/// or 5.
const QUIET_MOST_MS: f64 = 2.0;
/// How far either side of a change it's listened to for going quiet, in
/// seconds.
const AROUND: f64 = 0.25;
/// How long the clock's speed is measured over, in seconds.
const CLOCK_WINDOW: f64 = 0.025;
/// How long after a change the clock may take to settle at the new speed,
/// in seconds: the sound already made at the old one is heard first.
const SETTLE: f64 = 0.1;
/// How far the clock's speed may be from the one asked for, as a part of
/// it, once settled.
const SPEED_OFF: f64 = 0.1;

/// A player of the song and the mixer it plays to, mixed a buffer at a
/// time: what was heard, and where the clock was when. It reads the time
/// the frames mixed take to hear, not the system's.
struct Listener {
    player: Player,
    mixer: Arc<Mixer>,
    time: Time,
    /// When its first frame is heard.
    opened: Instant,
    /// What was heard, both channels as one, a frame each.
    heard: Vec<f32>,
    /// Frames heard as the clock was read, after each buffer, and where it
    /// was.
    clock: Vec<(usize, f64)>,
}

impl Listener {
    /// The song opened, playing as it opens or not, its sound queued; none
    /// where it isn't in `ignore/`.
    fn open(autoplay: bool) -> Option<Self> {
        let path = crate::testing::ignored(SONG)?;
        let mixer = Mixer::patient(RATE);
        // Read once, to step on from.
        let opened = Instant::now();
        let time = Time::stepped(opened);
        let player = Player::open(
            Source::File(path),
            Some(mixer.clone()),
            PlayerOptions {
                time: time.clone(),
                ..options(autoplay, false)
            },
        );
        let mut listener = Self {
            player,
            mixer,
            time,
            opened,
            heard: Vec::new(),
            clock: Vec::new(),
        };
        listener.landed();
        assert!(listener.player.info().is_some());
        Some(listener)
    }

    /// Opened paused where the song is steady, its sound queued.
    fn steady() -> Option<Self> {
        let mut listener = Self::open(false)?;
        listener.player.seek(Seconds(STEADY));
        listener.landed();
        Some(listener)
    }

    /// Once its sound is queued, for the seek on its way if there is one,
    /// and the player has it.
    fn landed(&mut self) {
        self.queued();
        self.player.tick();
        assert!(!self.player.is_buffering());
    }

    /// Once `QUEUED` seconds of its sound are.
    fn queued(&self) {
        let audio = self.player.shared().audio().unwrap();
        audio.wait_queued(QUEUED);
    }

    /// When `frame` is heard.
    fn at(&self, frame: usize) -> Instant {
        self.opened + Duration::from_secs_f64(secs(frame))
    }

    /// The frames heard so far.
    fn now(&self) -> usize {
        self.heard.len()
    }

    /// Mixed on for `seconds`, a buffer at a time, as an output asks for
    /// them, each heard once the one before has been, the clock read
    /// after each. While it plays, a buffer is mixed once sound for it is
    /// queued: a machine slow to decode holds the mix up, not makes it
    /// quiet.
    fn run(&mut self, seconds: f64) {
        let until = self.heard.len() + frames(seconds);
        let mut buffer = vec![0.0f32; BUFFER * 2];
        while self.heard.len() < until {
            let heard = self.at(self.heard.len());
            self.time.step_to(heard);
            if self.player.is_playing() {
                self.queued();
            }
            self.player.tick();
            self.mixer.mix(&mut buffer, 0.0, heard);
            let (frames, _) = buffer.as_chunks::<2>();
            self.heard.extend(frames.iter().map(|[l, r]| (l + r) / 2.0));
            self.time.step_to(self.at(self.heard.len()));
            self.clock.push((self.heard.len(), self.player.position()));
        }
    }

    /// Mixed on until sound is heard from frame `from` on, within
    /// `HEARD_WITHIN` of it: the frame it was first heard at.
    fn until_heard(&mut self, from: usize) -> usize {
        while self.first_heard(from) == self.heard.len() {
            assert!(
                self.heard.len() - from < frames(HEARD_WITHIN),
                "nothing heard"
            );
            self.run(0.005);
        }
        self.first_heard(from)
    }

    /// The first frame of sound heard from frame `from` on; past the
    /// last, if none is.
    fn first_heard(&self, from: usize) -> usize {
        self.heard[from..]
            .iter()
            .position(|x| x.abs() > 1e-6)
            .map_or(self.heard.len(), |frame| from + frame)
    }

    /// The longest it went quiet from `from` to `to`, frames heard, in
    /// milliseconds: pieces under `QUIET` of the song's loudness as heard
    /// then, the median of its pieces', one after another.
    fn quiet_ms(&self, from: usize, to: usize) -> f64 {
        let pieces: Vec<f32> = self.heard[from..to.min(self.heard.len())]
            .as_chunks::<PIECE>()
            .0
            .iter()
            .map(level)
            .collect();
        let mut sorted = pieces.clone();
        sorted.sort_by(f32::total_cmp);
        let loudness = sorted[sorted.len() / 2];
        assert!(loudness > 0.01, "nothing much heard: {loudness}");
        let (mut run, mut longest) = (0, 0);
        for piece in pieces {
            run = if piece < loudness * QUIET { run + 1 } else { 0 };
            longest = longest.max(run);
        }
        (longest * PIECE) as f64 * 1000.0 / f64::from(RATE)
    }

    /// The longest it went quiet `AROUND` a change at frame `change`, from
    /// the first sound heard; said so where it's too long.
    fn never_quiet(&self, change: usize, what: &str) {
        let from = self
            .first_heard(0)
            .max(change.saturating_sub(frames(AROUND)));
        let quiet = self.quiet_ms(from, change + frames(AROUND));
        assert!(
            quiet <= QUIET_MOST_MS,
            "{what}: quiet for {quiet} ms around the change"
        );
    }

    /// Where the clock was at `time`, in seconds heard, read between the
    /// two readings around it.
    fn position(&self, time: f64) -> Option<f64> {
        let after = self.clock.iter().position(|&(at, _)| secs(at) >= time)?;
        let (t1, p1) = self.clock[after];
        let (t0, p0) = self.clock[after.checked_sub(1)?];
        let (t0, t1) = (secs(t0), secs(t1));
        Some(p0 + (p1 - p0) * (time - t0) / (t1 - t0).max(1e-9))
    }

    /// That the clock moved at `speed`, give or take `SPEED_OFF`, in each
    /// `CLOCK_WINDOW` from `from` to `to`, in seconds heard.
    fn moved_at(&self, speed: f64, from: f64, to: f64, what: &str) {
        let to = to.min(self.clock.last().map_or(0.0, |&(at, _)| secs(at)));
        let mut start = from;
        let mut windows = 0;
        while start + CLOCK_WINDOW <= to {
            let moved =
                self.position(start + CLOCK_WINDOW).unwrap() - self.position(start).unwrap();
            let at = moved / CLOCK_WINDOW;
            assert!(
                (at - speed).abs() <= speed * SPEED_OFF,
                "{what}: the clock moved at {at}×, not {speed}×, {:.3} s after {from:.3}",
                start - from
            );
            start += CLOCK_WINDOW;
            windows += 1;
        }
        assert!(windows >= 4, "{what}: too short to tell");
    }
}

/// How loud `piece` is: its root mean square.
fn level(piece: &[f32; PIECE]) -> f32 {
    (piece.iter().map(|x| x * x).sum::<f32>() / PIECE as f32).sqrt()
}

/// Frames heard in `seconds`.
fn frames(seconds: f64) -> usize {
    (seconds * f64::from(RATE)) as usize
}

/// Seconds `frames` take to hear.
fn secs(frames: usize) -> f64 {
    frames as f64 / f64::from(RATE)
}

/// Played from where the song is steady at `before` for half a second,
/// then at `after` for one: it never goes quiet, and the clock moves at
/// each speed.
fn changed(before: f64, after: f64) {
    let Some(mut listener) = Listener::steady() else {
        return;
    };
    let what = format!("{before}× to {after}×");
    listener.player.set_speed(before);
    let played = listener.now();
    listener.player.play();
    listener.run(0.5);
    let change = listener.now();
    listener.player.set_speed(after);
    listener.run(1.0);
    listener.never_quiet(change, &what);
    let heard = listener.until_heard(played);
    listener.moved_at(before, secs(heard) + SETTLE, secs(change), &what);
    let end = secs(listener.now());
    listener.moved_at(after, secs(change) + SETTLE, end, &what);
}

#[test]
fn from_1_to_2_it_never_goes_quiet_and_the_clock_keeps_up() {
    changed(1.0, 2.0);
}

#[test]
fn from_2_to_half_it_never_goes_quiet_and_the_clock_keeps_up() {
    changed(2.0, 0.5);
}

#[test]
fn from_half_to_1_it_never_goes_quiet_and_the_clock_keeps_up() {
    changed(0.5, 1.0);
}

#[test]
fn changed_right_after_opening_it_starts_at_the_speed_and_never_goes_quiet() {
    // Opened playing, and at once moved on, as a file resumed is.
    let Some(mut listener) = Listener::open(true) else {
        return;
    };
    let what = "right after opening";
    let opened = listener.now();
    listener.player.seek(Seconds(STEADY));
    listener.player.set_speed(2.0);
    let heard = listener.until_heard(opened);
    listener.run(1.0);
    listener.never_quiet(heard, what);
    let end = secs(listener.now());
    listener.moved_at(2.0, secs(heard) + SETTLE, end, what);
}

#[test]
fn changed_right_after_a_seek_it_never_goes_quiet() {
    let Some(mut listener) = Listener::steady() else {
        return;
    };
    let what = "right after a seek";
    listener.player.play();
    listener.run(0.5);
    listener.player.seek(Seconds(STEADY_TOO));
    // As soon as it's heard from there.
    let landed = listener.until_heard(listener.now());
    let change = listener.now();
    listener.player.set_speed(2.0);
    listener.run(1.0);
    listener.never_quiet(change.max(landed + frames(AROUND)), what);
    let end = secs(listener.now());
    listener.moved_at(2.0, secs(change) + SETTLE, end, what);
}

#[test]
fn changed_while_paused_it_plays_on_at_the_speed_and_never_goes_quiet() {
    let Some(mut listener) = Listener::steady() else {
        return;
    };
    let what = "paused, then played";
    listener.player.play();
    listener.run(0.5);
    listener.player.pause();
    listener.run(0.3);
    listener.player.set_speed(2.0);
    listener.run(0.1);
    let played = listener.now();
    listener.player.play();
    let heard = listener.until_heard(played);
    listener.run(1.0);
    listener.never_quiet(heard + frames(AROUND), what);
    let end = secs(listener.now());
    listener.moved_at(2.0, secs(heard) + SETTLE, end, what);
}

#[test]
fn changed_faster_than_a_window_it_never_goes_quiet_and_ends_at_the_last() {
    let Some(mut listener) = Listener::steady() else {
        return;
    };
    let what = "changed faster than a window";
    listener.player.play();
    listener.run(0.5);
    let first = listener.now();
    // A change every 10 ms, a quarter of a window.
    for speed in [2.0, 0.5, 3.0, 1.25, 4.0, 0.75, 1.5, 0.25, 2.0] {
        listener.player.set_speed(speed);
        listener.run(0.01);
    }
    let last = listener.now();
    listener.run(1.0);
    listener.never_quiet(first, what);
    listener.never_quiet(last, what);
    let end = secs(listener.now());
    listener.moved_at(2.0, secs(last) + SETTLE, end, what);
}
