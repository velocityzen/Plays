use std::sync::LazyLock;
use std::time::{Duration, Instant};

use ffmpeg::codec::threading;
use hegel::TestCase;
use hegel::generators::{self as gs, Generator, PrintableGenerator};

use super::*;
use crate::testing::{bigger_clip, clip, parameters};

/// How long a decoder is kept unused in these tests: longer than any run,
/// so that the closing thread, which goes by the clock, lets none go. The
/// tests say when it's time.
const TTL: Duration = Duration::from_secs(3600);

/// What a decoder said to be on the GPU is on.
const ON_GPU: Hardware = Hardware {
    api: "a GPU",
    only: false,
};

/// The keys of the tests' decoders, each with the stream a decoder of it
/// opens for: of two streams, each on one thread or two; and of the first
/// with one byte of its extradata other, or tagged another color.
fn keys() -> Vec<(codec::Parameters, Key)> {
    let first = parameters(&clip());
    let mut extradata = ffmpeg_safe::extradata(&first).to_vec();
    *extradata.last_mut().unwrap() ^= 1;
    let other_byte = ffmpeg_safe::with_extradata(&first, &extradata).unwrap();
    let mut other_color = first.clone();
    // SAFETY: a plain number of parameters of our own.
    unsafe {
        (*other_color.as_mut_ptr()).color_primaries =
            ffmpeg::ffi::AVColorPrimaries::AVCOL_PRI_BT2020;
    }
    let mut keys: Vec<_> = [first.clone(), parameters(&bigger_clip())]
        .into_iter()
        .flat_map(|stream| [1, 2].map(|threads| (stream.clone(), Key::new(&stream, threads))))
        .collect();
    for other in [other_byte, other_color] {
        keys.push((first.clone(), Key::new(&other, 1)));
    }
    keys
}

/// A decoder in software of the stream of `parameters`, on one thread: as
/// the pool holds one on the GPU, and cheap to open and close.
fn software(parameters: &codec::Parameters) -> ffmpeg::decoder::Video {
    let mut context = codec::context::Context::from_parameters(parameters.clone()).unwrap();
    // `safe` only exists with older FFmpeg versions, hence the struct update.
    #[allow(clippy::needless_update)]
    context.set_threading(threading::Config {
        kind: threading::Type::Frame,
        count: 1,
        ..Default::default()
    });
    let codec = ffmpeg::decoder::find(context.id()).unwrap();
    context.decoder().open_as(codec).unwrap().video().unwrap()
}

/// Which decoder `decoder` is.
fn identity(decoder: &Pooled) -> usize {
    // SAFETY: only the address is read.
    unsafe { decoder.as_ptr() as usize }
}

/// Any policy keeping decoders unused for `TTL`, admitting freely: as
/// often keeping a few, which a run fills, as any number.
#[hegel::composite]
fn keeping(tc: &TestCase) -> Policy {
    Policy {
        reuse: tc.draw(gs::booleans()),
        idle_max: tc.draw(hegel::one_of!(
            gs::integers::<usize>().max_value(5),
            gs::integers::<usize>()
        )),
        idle_ttl: TTL,
        close_apart: tc.draw(gs::booleans()),
        admission: Admission::Free,
    }
}

/// A decoder the pool keeps, as the test has it: its key and identity,
/// and when it was let go of, between two instants.
struct Kept {
    key: usize,
    identity: usize,
    from: Instant,
    to: Instant,
}

/// A pool as decoders are opened, taken from it, let go of, kept past
/// their time, and closed, its policy changing; and what it should have
/// done.
struct Keeping {
    pool: &'static Pool,
    keys: Vec<(codec::Parameters, Key)>,
    policy: Policy,
    /// Decoders at work, with their keys where they're on the GPU.
    held: Vec<(Pooled, Option<usize>)>,
    /// What it keeps, the oldest first.
    kept: Vec<Kept>,
    stats: Stats,
}

impl Keeping {
    fn active(&self) -> usize {
        self.held.iter().filter(|(_, key)| key.is_some()).count()
    }

    /// The oldest `count` kept are closed, where `apart` or not.
    fn close_oldest(&mut self, count: usize, apart: bool) {
        self.kept.drain(..count);
        self.closed(count as u64, apart);
    }

    fn closed(&mut self, count: u64, apart: bool) {
        self.stats.closed += count;
        if !apart {
            self.stats.close_waits += count;
        }
    }

    fn note_open(&mut self) {
        let open = self.active() + self.kept.len();
        self.stats.peak_open = self.stats.peak_open.max(open);
        self.stats.peak_idle = self.stats.peak_idle.max(self.kept.len());
    }
}

#[hegel::state_machine]
impl Keeping {
    /// One opened anew, on the GPU or in software.
    #[rule]
    fn open(&mut self, tc: TestCase) {
        let key = tc.draw(gs::integers::<usize>().max_value(self.keys.len() - 1));
        let on_gpu = tc.draw(gs::booleans());
        let (stream, of) = &self.keys[key];
        let decoder = self
            .pool
            .register(software(stream), of.clone(), on_gpu.then_some(ON_GPU));
        assert!(!decoder.reused());
        assert_eq!(decoder.hardware(), on_gpu.then_some(ON_GPU));
        if on_gpu {
            self.stats.opened += 1;
        }
        self.held.push((decoder, on_gpu.then_some(key)));
        self.note_open();
    }

    /// The one it kept last of a key, where it reuses them.
    #[rule]
    fn take(&mut self, tc: TestCase) {
        let key = tc.draw(gs::integers::<usize>().max_value(self.keys.len() - 1));
        let taken = self.pool.take(&self.keys[key].1);
        let kept = (self.policy.reuse)
            .then(|| self.kept.iter().rposition(|kept| kept.key == key))
            .flatten();
        let Some(at) = kept else {
            assert!(taken.is_none(), "none kept of it, or none reused");
            return;
        };
        let taken = taken.expect("one kept of it");
        assert_eq!(identity(&taken), self.kept.remove(at).identity, "the last");
        assert!(taken.reused());
        assert_eq!(taken.hardware(), Some(ON_GPU));
        self.stats.reused += 1;
        self.held.push((taken, Some(key)));
    }

    /// One at work let go of, having failed to decode something or not.
    #[rule]
    fn let_go(&mut self, tc: TestCase) {
        if self.held.is_empty() {
            return;
        }
        let at = tc.draw(gs::integers::<usize>().max_value(self.held.len() - 1));
        let spoiled = tc.draw(gs::booleans());
        let (mut decoder, key) = self.held.remove(at);
        let identity = identity(&decoder);
        if spoiled {
            decoder.spoil();
        }
        let from = Instant::now();
        drop(decoder);
        let to = Instant::now();
        // In software, it's neither counted nor kept.
        let Some(key) = key else {
            return;
        };
        let policy = self.policy;
        if !(policy.reuse && policy.idle_max > 0) || spoiled {
            self.closed(1, policy.close_apart);
            return;
        }
        self.kept.push(Kept {
            key,
            identity,
            from,
            to,
        });
        let over = self.kept.len().saturating_sub(policy.idle_max);
        self.stats.expired += over as u64;
        self.close_oldest(over, policy.close_apart);
        self.note_open();
    }

    #[rule]
    fn set_policy(&mut self, tc: TestCase) {
        let policy = tc.draw(keeping());
        self.pool.set_policy(policy);
        let keep = if policy.reuse { policy.idle_max } else { 0 };
        let over = self.kept.len().saturating_sub(keep);
        self.stats.expired += over as u64;
        self.close_oldest(over, policy.close_apart);
        self.policy = policy;
    }

    /// Those kept past their time closed, at a moment that tells them from
    /// the rest: the oldest so many.
    #[rule]
    fn expire(&mut self, tc: TestCase) {
        if self.kept.is_empty() {
            drop(self.pool.state.lock().expired(Instant::now() + TTL));
            return;
        }
        let count = tc.draw(gs::integers::<usize>().max_value(self.kept.len()));
        let now = match count {
            0 => self.kept[0].from + TTL - Duration::from_nanos(1),
            _ => self.kept[count - 1].to + TTL,
        };
        // Let go of in the same instant as the last of them, the next
        // can't be told from it.
        if (self.kept.get(count)).is_some_and(|next| next.from + TTL <= now) {
            return;
        }
        drop(self.pool.state.lock().expired(now));
        self.stats.expired += count as u64;
        self.close_oldest(count, true);
    }

    #[rule]
    fn drain(&mut self, _: TestCase) {
        self.pool.drain();
        let count = self.kept.len();
        self.close_oldest(count, false);
    }

    #[rule]
    fn reset_stats(&mut self, _: TestCase) {
        self.pool.reset_stats();
        self.stats = Stats::default();
        self.note_open();
    }

    #[invariant]
    fn counts_those_at_work_and_kept(&self, _: TestCase) {
        assert_eq!(self.pool.counts(), (self.active(), self.kept.len()));
    }

    #[invariant]
    fn keeps_no_more_than_its_policy_does(&self, _: TestCase) {
        let keep = if self.policy.reuse {
            self.policy.idle_max
        } else {
            0
        };
        assert!(self.pool.counts().1 <= keep);
    }

    #[invariant]
    fn counts_what_it_did(&self, _: TestCase) {
        let (got, want) = (self.pool.stats(), self.stats);
        let counts = |stats: Stats| {
            (
                stats.opened,
                stats.reused,
                stats.closed,
                stats.close_waits,
                stats.expired,
                stats.peak_open,
                stats.peak_idle,
            )
        };
        assert_eq!(counts(got), counts(want));
    }
}

/// Decoders opened, taken, let go of, kept past their time and drained in
/// any order, under any policy: the one taken is the last kept of its key,
/// it keeps no more than its policy says, and it counts what it did.
#[hegel::test(test_cases = 300)]
fn it_keeps_and_closes_decoders_as_its_policy_says(tc: TestCase) {
    static POOL: LazyLock<Pool> = LazyLock::new(|| Pool::new(Policy::NONE));
    let pool = &*POOL;
    let policy = tc.draw(keeping());
    pool.set_policy(policy);
    pool.drain();
    pool.reset_stats();
    let keeping = Keeping {
        pool,
        keys: keys(),
        policy,
        held: Vec::new(),
        kept: Vec::new(),
        stats: Stats::default(),
    };
    hegel::stateful::machine(keeping).run(tc);
}

/// Any admission: capped as often at a few, which a run fills, as at any
/// number.
fn admissions() -> impl PrintableGenerator<Admission> {
    hegel::one_of!(
        gs::just(Admission::Free),
        gs::integers::<usize>().max_value(6).map(Admission::Cap),
        gs::integers::<usize>().map(Admission::Cap),
        gs::just(Admission::Adaptive),
    )
}

/// How far a clock moves: up to two of the while playback counts for, and
/// to either side of that.
fn moves() -> impl PrintableGenerator<Duration> {
    let nanos = |nanos: u64| Duration::from_nanos(nanos);
    let around = PLAYING_FOR.as_nanos() as u64;
    hegel::one_of!(
        gs::sampled_from(vec![Duration::ZERO, PLAYING_FOR - nanos(1), PLAYING_FOR,]),
        gs::integers::<u64>().max_value(2 * around).map(nanos),
    )
}

/// How many background packets may decode at once where playback takes
/// `share` of the hardware: 4 below a sixth, 2 below a third, else 1.
fn adaptive(share: f64) -> usize {
    if share < 1.0 / 6.0 {
        4
    } else if share < 1.0 / 3.0 {
        2
    } else {
        1
    }
}

/// The pool's background packets, permits taken and let go of as playback
/// comes and goes and time passes, and what room there should be.
struct Admitting {
    pool: &'static Pool,
    admission: Admission,
    now: Instant,
    /// Permits held, each counting against the room, whatever the admission
    /// was as it was taken.
    permits: Vec<Permit>,
    /// Playback as it was told: who, how many pixels a second, and when.
    playing: Vec<(u64, f64, Instant)>,
}

impl Admitting {
    /// The share of the hardware playback takes now.
    fn share(&self) -> f64 {
        let pixels: f64 = (self.playing.iter())
            .filter(|&&(_, _, at)| self.now.saturating_duration_since(at) < PLAYING_FOR)
            .map(|&(_, pixels, _)| pixels)
            .sum();
        pixels / CAPACITY
    }

    /// How many background packets may decode at once now: any number
    /// where it's free. Adaptive, by the share the pool sums, which
    /// `playback_takes_what_was_said_lately` checks.
    fn room(&self) -> Option<usize> {
        match self.admission {
            Admission::Free => None,
            Admission::Cap(most) => Some(most.max(1)),
            Admission::Adaptive => Some(adaptive(self.pool.playing_share(self.now))),
        }
    }

    fn held(&self) -> usize {
        self.permits.len()
    }
}

#[hegel::state_machine]
impl Admitting {
    /// A background packet that may decode now, or not: taken without
    /// waiting.
    #[rule]
    fn admit(&mut self, _: TestCase) {
        let permit = {
            let mut state = self.pool.state.lock();
            self.pool.admitted(&mut state, self.now)
        };
        let room = self.room();
        assert_eq!(
            permit.is_some(),
            room.is_none_or(|most| self.held() < most),
            "{} held of {room:?}",
            self.held()
        );
        if let Some(permit) = permit {
            self.permits.push(permit);
        }
    }

    /// Where it caps the room, one that waits only for room: as there is
    /// some, it doesn't wait.
    #[rule]
    fn admit_waiting(&mut self, _: TestCase) {
        let Admission::Cap(most) = self.admission else {
            return;
        };
        if self.held() >= most.max(1) {
            return;
        }
        let waits = self.pool.stats().admission_waits;
        let permit = self.pool.admit();
        assert_eq!(self.pool.stats().admission_waits, waits);
        assert_eq!(self.pool.waiting(), 0);
        self.permits.push(permit);
    }

    #[rule]
    fn let_go(&mut self, tc: TestCase) {
        if self.permits.is_empty() {
            return;
        }
        let at = tc.draw(gs::integers::<usize>().max_value(self.permits.len() - 1));
        drop(self.permits.remove(at));
    }

    #[rule]
    fn set_admission(&mut self, tc: TestCase) {
        let admission = tc.draw(admissions());
        self.pool.set_policy(Policy {
            admission,
            ..Policy::NONE
        });
        self.admission = admission;
    }

    /// One of a few playing decoders says how much it decodes, any number
    /// of pixels a second, infinite too: the pool holds those playing now
    /// alone, whatever its admission. (One that's no number, or negative,
    /// `whatever_playback_says_the_background_has_room_as_its_share_leaves`
    /// tells.)
    #[rule]
    fn play(&mut self, tc: TestCase) {
        let id = tc.draw(gs::integers::<u64>().min_value(1).max_value(4));
        let pixels = tc.draw(hegel::one_of!(
            gs::floats::<f64>().min_value(0.0).max_value(2.0 * CAPACITY),
            gs::floats::<f64>().min_value(0.0)
        ));
        self.pool.playing_at(id, pixels, self.now);
        match self.playing.iter_mut().find(|(at, _, _)| *at == id) {
            Some(playing) => *playing = (id, pixels, self.now),
            None => self.playing.push((id, pixels, self.now)),
        }
        let now = (self.playing.iter())
            .filter(|&&(_, _, at)| self.now.saturating_duration_since(at) < PLAYING_FOR)
            .count();
        assert_eq!(
            self.pool.state.lock().playing.len(),
            now,
            "those playing now"
        );
    }

    #[rule]
    fn pass(&mut self, tc: TestCase) {
        self.now += tc.draw(moves());
    }

    /// As said lately, summed: in an order of its own, as the pool forgets
    /// one gone quiet and puts it last when it plays again. Each sum of at
    /// most 4 numbers, none negative, is within 3 epsilons of the true one,
    /// so the two within 6.
    #[invariant]
    fn playback_takes_what_was_said_lately(&self, _: TestCase) {
        let (got, want) = (self.pool.playing_share(self.now), self.share());
        let near = want.is_finite() && (got - want).abs() <= want * 6.0 * f64::EPSILON;
        assert!(got == want || near, "{got} where {want}");
    }

    #[invariant]
    fn counts_the_permits_held(&self, _: TestCase) {
        assert_eq!(self.pool.state.lock().background, self.held());
    }
}

/// Background packets admitted and let go of as playback comes and goes,
/// the admission changing: there's room for one just when fewer than its
/// admission's most are decoding.
#[hegel::test(test_cases = 1000)]
fn a_background_packet_has_room_just_when_fewer_than_the_most_decode(tc: TestCase) {
    let pool: &'static Pool = Box::leak(Box::new(Pool::new(Policy::NONE)));
    let admission = tc.draw(admissions());
    pool.set_policy(Policy {
        admission,
        ..Policy::NONE
    });
    let admitting = Admitting {
        pool,
        admission,
        now: Instant::now(),
        permits: Vec::new(),
        playing: Vec::new(),
    };
    hegel::stateful::machine(admitting).run(tc);
}

/// Whatever playback says it decodes, any number, infinite, negative or
/// not one, the background has room for 4 packets at a time while it
/// takes less than a sixth of the hardware, 2 below a third, else 1: one
/// at least.
#[hegel::test]
fn whatever_playback_says_the_background_has_room_as_its_share_leaves(tc: TestCase) {
    let pool: &'static Pool = Box::leak(Box::new(Pool::new(Policy {
        admission: Admission::Adaptive,
        ..Policy::NONE
    })));
    let now = Instant::now();
    // Any number, or one that takes the share to a bound or just past it.
    let bounds = vec![
        CAPACITY / 6.0,
        CAPACITY / 3.0,
        CAPACITY / 12.0,
        1e9 + 1.0,
        2e9 - 1.0,
    ];
    let told = tc.draw(
        gs::vecs(hegel::one_of!(
            gs::floats::<f64>(),
            gs::sampled_from(bounds)
        ))
        .max_size(6),
    );
    for (id, &pixels) in told.iter().enumerate() {
        pool.playing_at(id as u64, pixels, now);
    }
    let share = told.iter().sum::<f64>() / CAPACITY;
    let permits: Vec<_> = std::iter::from_fn(|| pool.admitted(&mut pool.state.lock(), now))
        .take(5)
        .collect();
    assert_eq!(permits.len(), adaptive(share), "a share of {share}");
}
