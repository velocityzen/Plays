//! A speed change heard through a player and its mixer, on real music put
//! in `ignore/`, mixed in real time as an output would: the sound never
//! goes quiet, and the clock moves at the speed before and after.

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::media::audio::Mixer;
use crate::media::player::Player;
use crate::media::source::Source;
use crate::media::tests::{options, wait_until};

/// A song whose sound is steady from `STEADY` s and from `STEADY_TOO` s
/// on, for a few seconds: no millisecond of it there quiet, as `QUIET`
/// has it, but for one now and then.
const SONG: &str = "01 Рэп больше не кал.m4a";
const STEADY: f64 = 147.0;
const STEADY_TOO: f64 = 154.0;

const RATE: u32 = 48_000;
/// Frames the mixer is asked for at once, as an output's buffer.
const BUFFER: usize = 256;
/// A piece of what's heard, looked at for being quiet: a millisecond.
const PIECE: usize = 48;
/// A piece is quiet under this part of the song's loudness there.
const QUIET: f32 = 0.1;
/// The longest a change may go quiet, in milliseconds: as long as the song
/// itself does here, no more. A window faded in from silence goes quiet 4
/// or 5; FFWD's limit, a gap that's heard, is 30.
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

/// A moment: frames heard by then, and seconds since the song opened.
#[derive(Clone, Copy)]
struct Mark {
    frame: usize,
    time: f64,
}

/// A player of the song and the mixer it plays to, mixed in real time:
/// what was heard, and where the clock was when.
struct Listener {
    player: Player,
    mixer: Arc<Mixer>,
    opened: Instant,
    /// What was heard, both channels as one, a frame each.
    heard: Vec<f32>,
    /// When the clock was read, in seconds since opened, the frames heard
    /// by then, and where it was.
    clock: Vec<(f64, usize, f64)>,
}

impl Listener {
    /// The song opened, playing as it opens or not; none where it isn't
    /// in `ignore/`.
    fn open(autoplay: bool) -> Option<Self> {
        let path = crate::testing::ignored(SONG)?;
        let mixer = Mixer::detached(RATE);
        let mut player = Player::open(
            Source::File(path),
            Some(mixer.clone()),
            options(autoplay, false),
        );
        assert!(wait_until(Duration::from_secs(5), || {
            player.tick();
            player.info().is_some()
        }));
        Some(Self {
            player,
            mixer,
            opened: Instant::now(),
            heard: Vec::new(),
            clock: Vec::new(),
        })
    }

    /// Opened paused where the song is steady, its sound queued.
    fn steady() -> Option<Self> {
        let mut listener = Self::open(false)?;
        listener.player.seek(STEADY);
        listener.landed();
        Some(listener)
    }

    /// Once the seek on its way has landed and its sound is queued.
    fn landed(&mut self) {
        assert!(wait_until(Duration::from_secs(5), || {
            self.player.tick();
            !self.player.is_seeking()
        }));
        std::thread::sleep(Duration::from_millis(300));
        self.player.tick();
    }

    fn now(&self) -> Mark {
        Mark {
            frame: self.heard.len(),
            time: self.opened.elapsed().as_secs_f64(),
        }
    }

    /// Mixed on for `seconds`, as an output asks for it: each buffer when
    /// it's due, and told it's heard then, though a busy machine gets to
    /// it a little late.
    fn run(&mut self, seconds: f64) {
        let start = Instant::now();
        let from = self.heard.len();
        let mut buffer = vec![0.0f32; BUFFER * 2];
        while start.elapsed().as_secs_f64() < seconds {
            self.player.tick();
            let due = from + (start.elapsed().as_secs_f64() * f64::from(RATE)) as usize;
            while self.heard.len() < due {
                let mixed = (self.heard.len() - from) as f64 / f64::from(RATE);
                let heard = start + Duration::from_secs_f64(mixed);
                self.mixer.mix(&mut buffer, 0.0, heard);
                let (frames, _) = buffer.as_chunks::<2>();
                self.heard.extend(frames.iter().map(|[l, r]| (l + r) / 2.0));
            }
            let time = self.opened.elapsed().as_secs_f64();
            self.clock
                .push((time, self.heard.len(), self.player.position()));
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Mixed on until sound is heard from `from` on, for up to five
    /// seconds, as long as a busy machine takes to decode it: when it was.
    fn until_heard(&mut self, from: Mark) -> Mark {
        let start = Instant::now();
        while self.first_heard(from.frame) == self.heard.len() {
            assert!(start.elapsed() < Duration::from_secs(5), "nothing heard");
            self.run(0.005);
        }
        self.mark(self.first_heard(from.frame))
    }

    /// The moment `frame` was heard by: when the clock was first read once
    /// it had been.
    fn mark(&self, frame: usize) -> Mark {
        let time = self
            .clock
            .iter()
            .find(|&&(_, heard, _)| heard >= frame)
            .map_or_else(|| self.now().time, |&(time, _, _)| time);
        Mark { frame, time }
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

    /// The longest it went quiet `AROUND` a change at `mark`, from the
    /// first sound heard; said so where it's too long.
    fn never_quiet(&self, mark: Mark, what: &str) {
        let from = self
            .first_heard(0)
            .max(mark.frame.saturating_sub(seconds(AROUND)));
        let quiet = self.quiet_ms(from, mark.frame + seconds(AROUND));
        assert!(
            quiet <= QUIET_MOST_MS,
            "{what}: quiet for {quiet} ms around the change"
        );
    }

    /// Where the clock was at `time`, read between the two readings around
    /// it.
    fn position(&self, time: f64) -> Option<f64> {
        let after = self.clock.iter().position(|&(at, _, _)| at >= time)?;
        let (t1, _, p1) = self.clock[after];
        let (t0, _, p0) = self.clock[after.checked_sub(1)?];
        Some(p0 + (p1 - p0) * (time - t0) / (t1 - t0).max(1e-9))
    }

    /// That the clock moved at `speed`, give or take `SPEED_OFF`, in each
    /// `CLOCK_WINDOW` from `from` to `to`, in seconds since opened.
    fn moved_at(&self, speed: f64, from: f64, to: f64, what: &str) {
        let to = to.min(self.clock.last().map_or(0.0, |&(time, _, _)| time));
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
fn seconds(seconds: f64) -> usize {
    (seconds * f64::from(RATE)) as usize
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
    listener.moved_at(before, heard.time + SETTLE, change.time, &what);
    listener.moved_at(after, change.time + SETTLE, listener.now().time, &what);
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
    let opened = listener.now();
    listener.player.seek(STEADY);
    listener.player.set_speed(2.0);
    let heard = listener.until_heard(opened);
    listener.run(1.0);
    listener.never_quiet(heard, "right after opening");
    listener.moved_at(
        2.0,
        heard.time + SETTLE,
        listener.now().time,
        "right after opening",
    );
}

#[test]
fn changed_right_after_a_seek_it_never_goes_quiet() {
    let Some(mut listener) = Listener::steady() else {
        return;
    };
    listener.player.play();
    listener.run(0.5);
    let sought = listener.now();
    listener.player.seek(STEADY_TOO);
    // As soon as it's heard from there.
    let landed = listener.until_heard(Mark {
        frame: listener.heard.len(),
        ..sought
    });
    let change = listener.now();
    listener.player.set_speed(2.0);
    listener.run(1.0);
    listener.never_quiet(
        Mark {
            frame: change.frame.max(landed.frame + seconds(AROUND)),
            ..change
        },
        "right after a seek",
    );
    listener.moved_at(
        2.0,
        change.time + SETTLE,
        listener.now().time,
        "right after a seek",
    );
}

#[test]
fn changed_while_paused_it_plays_on_at_the_speed_and_never_goes_quiet() {
    let Some(mut listener) = Listener::steady() else {
        return;
    };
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
    listener.never_quiet(
        Mark {
            frame: heard.frame + seconds(AROUND),
            ..heard
        },
        "paused, then played",
    );
    listener.moved_at(
        2.0,
        heard.time + SETTLE,
        listener.now().time,
        "paused, then played",
    );
}

#[test]
fn changed_faster_than_a_window_it_never_goes_quiet_and_ends_at_the_last() {
    let Some(mut listener) = Listener::steady() else {
        return;
    };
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
    let what = "changed faster than a window";
    listener.never_quiet(first, what);
    listener.never_quiet(last, what);
    listener.moved_at(2.0, last.time + SETTLE, listener.now().time, what);
}
