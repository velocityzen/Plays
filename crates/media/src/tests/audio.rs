use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::thread;

use effects::{Bands, Equalizer};

use super::super::spectrum::{BANDS, Spectrum};
use super::*;

/// The system's allocator, counting what a thread watching allocates
/// and frees.
struct Watched;

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    static SEEN: Cell<usize> = const { Cell::new(0) };
}

fn note() {
    let _ = WATCHING.try_with(|watching| {
        if watching.get() {
            SEEN.with(|seen| seen.set(seen.get() + 1));
        }
    });
}

// SAFETY: every call goes on to the system allocator as it came.
unsafe impl GlobalAlloc for Watched {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        // SAFETY: the caller's promises about `layout`, passed on.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note();
        // SAFETY: as for `alloc`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note();
        // SAFETY: `ptr` came from this allocator, so from `System`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note();
        // SAFETY: as for `dealloc`, and the caller's promise about
        // `new_size`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Watched = Watched;

/// How many times `f` allocates or frees on this thread.
fn allocations(f: impl FnOnce()) -> usize {
    SEEN.with(|seen| seen.set(0));
    WATCHING.with(|watching| watching.set(true));
    f();
    WATCHING.with(|watching| watching.set(false));
    SEEN.with(Cell::get)
}

impl AudioQueue {
    /// Media time of the next frame that will be heard.
    pub(super) fn read_pts(&self) -> Option<f64> {
        self.heard_before(0.0, 1.0)
    }
}

/// A playing player in `mixer`, a tenth of a second queued.
fn playing_in(mixer: &Mixer) -> Arc<AudioSource> {
    let clock = Arc::new(Clock::new());
    clock.start();
    let source = Arc::new(AudioSource::new(
        clock,
        Arc::new(AtomicU64::new(0)),
        mixer.sample_rate(),
        1.0,
    ));
    mixer.add_source(source.clone());
    source.playing.store(true, Ordering::Relaxed);
    source.push(ramp(2400, 0.0, 48_000));
    source.push(ramp(2400, 0.05, 48_000));
    source
}

#[test]
fn mixing_takes_and_lets_go_of_no_memory() {
    let mixer = Mixer::detached(48_000);
    let source = playing_in(&mixer);
    // Through the first chunk, into the second.
    let mut mix = vec![0.0; 3000 * SOURCE_CHANNELS];
    let seen = allocations(|| mixer.mix(&mut mix, 0.0, Instant::now()));
    assert_eq!(seen, 0, "the mixer allocated or freed");
    // Each frame's samples are its index in its chunk.
    let heard = |frame: usize| mix[frame * SOURCE_CHANNELS];
    assert_eq!(
        (heard(2399), heard(2400), heard(2999)),
        (2399.0, 0.0, 599.0)
    );
    assert_eq!(source.queue.lock().buffered_frames, 1800);
    // The one played is let go of by the decoder, as it queues more.
    source.push(ramp(2400, 0.1, 48_000));
    assert_eq!(source.queue.lock().chunks.len(), 2);
}

/// A player in `mixer`, `frames` queued, playing or waiting (`playing`).
fn queued_in(mixer: &Mixer, frames: usize, playing: bool) -> Arc<AudioSource> {
    let source = Arc::new(AudioSource::new(
        Arc::new(Clock::new()),
        Arc::new(AtomicU64::new(0)),
        mixer.sample_rate(),
        1.0,
    ));
    mixer.add_source(source.clone());
    source.playing.store(playing, Ordering::Relaxed);
    source.push(ramp(frames, 0.0, 48_000));
    source
}

/// What's heard at `frame` of `mix`, its left side.
fn heard(mix: &[f32], frame: usize) -> f32 {
    mix[frame * SOURCE_CHANNELS]
}

#[test]
fn a_mixer_a_test_drives_mixes_the_sound_of_each_step_its_time_takes_and_no_more() {
    let time = Time::stepped(Instant::now());
    let mixer = Mixer::on(48_000, 1.0, time.clone());
    let source = queued_in(&mixer, 4800, true);
    let left = || source.queue.lock().buffered_frames;
    // Driven, a step of 30 ms mixes 30 ms of it.
    mixer.set_driven(true);
    time.step(Duration::from_millis(30));
    mixer.mix_driven(Duration::from_millis(30));
    assert_eq!(left(), 4800 - 1440);
    // Not driven, as once its output plays through a device, none.
    mixer.set_driven(false);
    time.step(Duration::from_millis(30));
    mixer.mix_driven(Duration::from_millis(30));
    assert_eq!(left(), 4800 - 1440);
}

/// A mixer a test drives waits for a player's queue, or the list of
/// players, another thread holds, and mixes all of the step. Not driven,
/// it waits for neither again.
#[test]
fn a_mixer_a_test_drives_waits_for_a_lock_another_thread_holds() {
    use crate::tests::{read_waiting_on_held, read_while_held};
    let time = Time::stepped(Instant::now());
    let mixer = Mixer::on(48_000, 1.0, time.clone());
    let source = queued_in(&mixer, 4800, true);
    let left = || source.queue.lock().buffered_frames;
    mixer.set_driven(true);
    time.step(Duration::from_millis(30));
    read_waiting_on_held(&source.queue, || {
        mixer.mix_driven(Duration::from_millis(30));
    });
    assert_eq!(left(), 4800 - 1440);
    time.step(Duration::from_millis(30));
    read_waiting_on_held(&mixer.sources, || {
        mixer.mix_driven(Duration::from_millis(30));
    });
    assert_eq!(left(), 4800 - 2880);

    mixer.set_driven(false);
    let mut mix = vec![1.0; 480 * SOURCE_CHANNELS];
    read_while_held(&source.queue, || mixer.mix(&mut mix, 0.0, Instant::now()));
    assert!(
        mix.iter().all(|&sample| sample == 0.0),
        "heard the queue held"
    );
    assert_eq!(left(), 4800 - 2880);
}

#[test]
fn a_files_sound_run_out_runs_straight_into_the_next_heard_once() {
    // Whichever the mixer has first.
    for next_first in [false, true] {
        let mixer = Mixer::detached(48_000);
        let (first, next) = if next_first {
            let next = queued_in(&mixer, 2400, false);
            (queued_in(&mixer, 1000, true), next)
        } else {
            let first = queued_in(&mixer, 1000, true);
            (first, queued_in(&mixer, 2400, false))
        };
        first.finish(0);
        *first.then.lock() = Some(next.clone());
        let mut mix = vec![0.0; 1500 * SOURCE_CHANNELS];
        let seen = allocations(|| mixer.mix(&mut mix, 0.0, Instant::now()));
        assert_eq!(seen, 0, "the mixer allocated or freed");
        // The first's last frame, then the next's, straight after it.
        assert_eq!(
            [999, 1000, 1001, 1499].map(|frame| heard(&mix, frame)),
            [999.0, 0.0, 1.0, 499.0]
        );
        assert!(
            next.playing.load(Ordering::Relaxed),
            "it plays from then on"
        );
        assert!(next.started_by_previous.load(Ordering::Relaxed));
        // On its own from where it was, once.
        mixer.mix(&mut mix, 0.0, Instant::now());
        assert_eq!([0, 1499].map(|frame| heard(&mix, frame)), [500.0, 1999.0]);
    }
}

/// A file's sound run out right at the end of a mix runs into the next
/// then, heard from the start of the next mix: its player, which sees it
/// ran out, may stop it before that. Run dry there with more of its file
/// to come, it doesn't.
#[test]
fn a_files_sound_run_out_at_a_mixs_end_runs_into_the_next_from_the_next_mix() {
    let mut mix = vec![0.0; 1000 * SOURCE_CHANNELS];
    for finished in [true, false] {
        let mixer = Mixer::detached(48_000);
        let first = queued_in(&mixer, 1000, true);
        let next = queued_in(&mixer, 2400, false);
        *first.then.lock() = Some(next.clone());
        if finished {
            first.finish(0);
        } else {
            first.end(0);
        }
        mixer.mix(&mut mix, 0.0, Instant::now());
        assert_eq!(heard(&mix, 999), 999.0);
        assert_eq!(next.started_by_previous.load(Ordering::Relaxed), finished);
        assert_eq!(next.playing.load(Ordering::Relaxed), finished);
        // Its player stops it, as it ran out.
        first.playing.store(false, Ordering::Relaxed);
        mixer.mix(&mut mix, 0.0, Instant::now());
        let then = [0, 1, 999].map(|frame| heard(&mix, frame));
        if finished {
            assert_eq!(then, [0.0, 1.0, 999.0], "the next from its start");
        } else {
            assert_eq!(then, [0.0; 3], "nothing");
        }
    }
}

#[test]
fn a_sound_runs_into_the_next_only_at_its_files_end_and_once_that_has_some() {
    let mixer = Mixer::detached(48_000);
    let mut mix = vec![0.0; 1500 * SOURCE_CHANNELS];
    let first = queued_in(&mixer, 1000, true);
    let next = queued_in(&mixer, 2400, false);
    *first.then.lock() = Some(next.clone());

    // Run dry for now, more of its file still to come: none of the next.
    first.end(0);
    mixer.mix(&mut mix, 0.0, Instant::now());
    assert_eq!([999, 1001].map(|frame| heard(&mix, frame)), [999.0, 0.0]);
    assert!(!next.playing.load(Ordering::Relaxed));

    // Its file's end, the next with nothing queued yet.
    next.clear(1);
    next.serial.store(1, Ordering::Relaxed);
    first.finish(0);
    mixer.mix(&mut mix, 0.0, Instant::now());
    assert_eq!(heard(&mix, 1), 0.0, "nothing to run into");
    // Some, but for a seek before its latest.
    next.push(ramp(2400, 0.0, 48_000));
    next.serial.store(2, Ordering::Relaxed);
    mixer.mix(&mut mix, 0.0, Instant::now());
    assert_eq!(heard(&mix, 1), 0.0, "none from before its seek");
    assert!(!next.playing.load(Ordering::Relaxed));
    // Some for its latest: heard from the start of the next mix.
    next.clear(2);
    next.push(ramp(2400, 0.0, 48_000));
    mixer.mix(&mut mix, 0.0, Instant::now());
    assert_eq!(
        [0, 1, 1499].map(|frame| heard(&mix, frame)),
        [0.0, 1.0, 1499.0]
    );
    assert_eq!(next.previous_serial.load(Ordering::Relaxed), 0);

    // One playing already isn't run into, but plays on its own.
    let mixer = Mixer::detached(48_000);
    let first = queued_in(&mixer, 1000, true);
    let next = queued_in(&mixer, 2400, true);
    first.finish(0);
    *first.then.lock() = Some(next.clone());
    mixer.mix(&mut mix, 0.0, Instant::now());
    assert_eq!(
        [999, 1001].map(|frame| heard(&mix, frame)),
        [1998.0, 1001.0]
    );
    assert!(!next.started_by_previous.load(Ordering::Relaxed));

    // Sought again after its file's end, it runs dry there for now: not
    // into the next.
    let mixer = Mixer::detached(48_000);
    let first = queued_in(&mixer, 1000, true);
    let next = queued_in(&mixer, 2400, false);
    *first.then.lock() = Some(next.clone());
    first.finish(0);
    first.clear(1);
    first.serial.store(1, Ordering::Relaxed);
    first.push(ramp(1000, 0.0, 48_000));
    first.end(1);
    mixer.mix(&mut mix, 0.0, Instant::now());
    assert_eq!([999, 1001].map(|frame| heard(&mix, frame)), [999.0, 0.0]);
    assert!(!next.playing.load(Ordering::Relaxed));

    // Nor does one set to run into nothing.
    let mixer = Mixer::detached(48_000);
    let alone = queued_in(&mixer, 1000, true);
    let waiting = queued_in(&mixer, 2400, false);
    alone.finish(0);
    mixer.mix(&mut mix, 0.0, Instant::now());
    assert_eq!([999, 1001].map(|frame| heard(&mix, frame)), [999.0, 0.0]);
    assert!(!waiting.playing.load(Ordering::Relaxed));
}

/// A mix while another thread holds a player's queue, or the list of
/// players, waits for neither: it goes on without them, silent.
#[test]
fn a_mix_waits_for_no_other_thread() {
    use crate::tests::read_while_held;
    let mixer = Mixer::detached(48_000);
    let source = playing_in(&mixer);
    let mut mix = vec![1.0; 480 * SOURCE_CHANNELS];
    let silent = |mix: &[f32]| mix.iter().all(|&sample| sample == 0.0);

    read_while_held(&source.queue, || mixer.mix(&mut mix, 0.0, Instant::now()));
    assert!(silent(&mix), "heard the queue held");
    mix.fill(1.0);
    read_while_held(&mixer.sources, || mixer.mix(&mut mix, 0.0, Instant::now()));
    assert!(silent(&mix), "heard with the list held");
    // Let go, it's heard.
    mixer.mix(&mut mix, 0.0, Instant::now());
    assert!(!silent(&mix));
}

/// Without a test's hooks, a mixer reaches for a lock as long as the app's
/// does, no test drives it on any time, and a change to what's queued or
/// an output falling asleep tells nothing and waits for nothing.
#[test]
fn without_a_tests_hooks_a_mixer_reaches_as_the_apps_and_nothing_is_told() {
    assert_eq!(size_of::<Unhooked>(), 0);
    assert_eq!(MixerHooks::reach(&Unhooked), Some(LOCK_REACH));
    assert!(!MixerHooks::driving(
        &Unhooked,
        &Time::stepped(Instant::now())
    ));
    MixerHooks::let_go(&Unhooked);
    let seen = crate::testing::changes_here();
    MixerHooks::sleeping(&Unhooked, true);
    MixerHooks::sleeping(&Unhooked, false);
    SourceHooks::published(&Unhooked);
    assert_eq!(crate::testing::changes_here(), seen);
}

/// A test's mixer reaches for a lock as the app's does till a test drives
/// it, and a patient one as long as it takes. A test drives a mixer on a
/// test's time, not the system's, till it lets go. Each time its output
/// falls asleep is a nap and a change, and waking is a change.
#[test]
fn a_tests_mixer_reaches_as_the_apps_till_driven_and_tells_each_nap() {
    let mixer = Mixer::detached(48_000);
    assert_eq!(mixer.reach(), Some(LOCK_REACH));
    assert!(!mixer.hand_to_test(), "on the system's time");
    assert_eq!(mixer.reach(), Some(LOCK_REACH));
    let stepped = Mixer::on(48_000, 1.0, Time::stepped(Instant::now()));
    assert!(stepped.hand_to_test());
    assert_eq!(stepped.reach(), None);
    stepped.let_go_by_test();
    assert_eq!(stepped.reach(), Some(LOCK_REACH));
    mixer.set_driven(true);
    assert_eq!(mixer.reach(), None);
    assert_eq!(Mixer::patient(48_000).reach(), None);
    let seen = crate::testing::changes_here();
    mixer.hooks.sleeping(true);
    assert!(mixer.asleep());
    assert_eq!(mixer.naps(), 1);
    mixer.hooks.sleeping(false);
    assert!(!mixer.asleep());
    assert_eq!(mixer.naps(), 1, "waking is no nap");
    assert_eq!(crate::testing::changes_here(), seen + 2);
}

/// A change its decoder or player makes to what a source has queued is a
/// change: a test waiting for sound looks again then.
#[test]
fn a_change_to_what_a_source_queued_is_a_change() {
    let mixer = Mixer::detached(48_000);
    let source = playing_in(&mixer);
    let seen = crate::testing::changes_here();
    source.push(ramp(480, 0.0, 48_000));
    assert!(crate::testing::changes_here() > seen, "pushed");
    let seen = crate::testing::changes_here();
    source.clear(1);
    assert!(crate::testing::changes_here() > seen, "cleared");
}

/// A mixer that waits for each lock, as a test's may, is caught waiting.
#[test]
#[should_panic(expected = "it waited on the lock held")]
fn a_mix_that_waits_for_the_queue_held_is_caught() {
    use crate::tests::read_while_held;
    let mixer = Mixer::patient(48_000);
    let source = playing_in(&mixer);
    let mut mix = vec![0.0; 480 * SOURCE_CHANNELS];
    read_while_held(&source.queue, || mixer.mix(&mut mix, 0.0, Instant::now()));
}

/// Where what `source` has queued is heard from, and how much there is.
fn queued_from(source: &AudioSource) -> (Option<f64>, usize) {
    let queue = source.queue.lock();
    (queue.read_pts(), queue.buffered_frames)
}

#[test]
fn a_frame_step_passes_over_the_sound_before_it_queued_or_to_come() {
    let mixer = Mixer::detached(48_000);
    // An eighth of a second queued, paused.
    let source = queued_in(&mixer, 6000, false);
    source.pass_over(0.0625);
    assert_eq!(queued_from(&source), (Some(0.0625), 3000), "half of it");

    // Further than what's queued: what's decoded on is heard from there.
    source.pass_over(0.3125);
    assert_eq!(queued_from(&source), (None, 0));
    source.push(ramp(6000, 0.125, 48_000));
    assert_eq!(queued_from(&source), (None, 0), "all of it before then");
    source.push(ramp(6000, 0.25, 48_000));
    assert_eq!(queued_from(&source), (Some(0.3125), 3000));
    source.playing.store(true, Ordering::Relaxed);
    let mut mix = vec![0.0; 16 * SOURCE_CHANNELS];
    mixer.mix(&mut mix, 0.0, Instant::now());
    assert_eq!(heard(&mix, 0), 3000.0, "heard from where it went");

    // Heard later than the picture: passed over as much less far.
    let delayed = queued_in(&mixer, 6000, false);
    delayed.delay.store(0.0625);
    delayed.pass_over(0.125);
    assert_eq!(queued_from(&delayed), (Some(0.0625), 3000));
}

#[test]
fn a_frame_step_passes_over_no_sound_of_another_seek() {
    let mixer = Mixer::detached(48_000);
    // A seek on its way: what's queued is from before it, let go of anyway.
    let behind = queued_in(&mixer, 6000, false);
    behind.serial.store(1, Ordering::Release);
    behind.pass_over(0.0625);
    assert_eq!(queued_from(&behind), (Some(0.0), 6000));

    // A seek's sound is heard from where it went, nothing passed over.
    let stepped = queued_in(&mixer, 6000, false);
    stepped.pass_over(0.5);
    stepped.clear(1);
    stepped.push(ramp(6000, 0.25, 48_000));
    assert_eq!(queued_from(&stepped), (Some(0.25), 6000));
}

/// `frames` of stereo, each frame's samples its index.
fn ramp(frames: usize, pts: f64, rate: u32) -> AudioChunk {
    AudioChunk {
        pts,
        samples: (0..frames).flat_map(|i| [i as f32; 2]).collect(),
        pos: 0,
        rate,
        boosted: false,
        pauses: Vec::new(),
    }
}

/// A player's sound, none queued, at 48 kHz.
fn sound() -> Arc<AudioSource> {
    Arc::new(AudioSource::new(
        Arc::new(Clock::new()),
        Arc::new(AtomicU64::new(0)),
        48_000,
        1.0,
    ))
}

#[test]
fn a_test_waiting_for_sound_is_woken_as_its_decoder_queues_it() {
    let source = sound();
    let decoder = thread::spawn({
        let source = source.clone();
        // Half a second, 50 ms at a time.
        move || {
            for chunk in 0..10 {
                source.push(ramp(2400, f64::from(chunk) * 0.05, 48_000));
            }
        }
    });
    source.wait_queued(0.4);
    assert!(source.queued().1 >= 0.4, "{:?}", source.queued());
    decoder.join().unwrap();
}

#[test]
fn sound_for_another_seek_or_too_little_isnt_what_a_test_waits_for() {
    let source = sound();
    let has = |seconds| source.has_queued(&source.queue.lock(), seconds);
    source.push(ramp(24_000, 0.0, 48_000));
    assert!(has(0.5));
    // A seek on its way: what was queued is the seek before's.
    source.serial.store(1, Ordering::Release);
    assert!(!has(0.1));
    source.clear(1);
    assert!(!has(0.1));
    source.push(ramp(2400, 3.0, 48_000));
    assert!(!has(0.1));
    assert!(has(0.05));
    source.push(ramp(2400, 3.05, 48_000));
    assert!(has(0.1));
    // Less than asked for, but all there is.
    source.end(1);
    assert!(has(1.0));
}

#[test]
fn resamples_linearly() {
    let ramp: Vec<f32> = (0..8).flat_map(|i| [i as f32, -(i as f32)]).collect();
    let up = resample(&ramp, 24_000, 48_000);
    assert_eq!(up.len(), 32);
    assert_eq!(&up[..6], &[0.0, 0.0, 0.5, -0.5, 1.0, -1.0]);
    let down = resample(&ramp, 48_000, 24_000);
    assert_eq!(down, [0.0, 0.0, 2.0, -2.0, 4.0, -4.0, 6.0, -6.0]);
    assert_eq!(resample(&ramp, 48_000, 48_000), ramp);
}

#[test]
fn what_is_queued_follows_the_mixer_to_another_rate() {
    let mut queue = AudioQueue::new(48_000);
    let mut chunk = ramp(4800, 1.0, 48_000);
    chunk.pos = 2400;
    queue.push(chunk);
    assert_eq!(queue.buffered_frames, 2400);
    assert_eq!(queue.read_pts(), Some(1.05));

    queue.set_rate(24_000);
    assert_eq!(queue.rate, 24_000);
    assert_eq!(queue.buffered_frames, 1200);
    assert_eq!(queue.read_pts(), Some(1.05));
    assert!((queue.buffered_seconds() - 0.05).abs() < 1e-9);
    // It goes on from where it was: frame 2400, then every other one.
    let chunk = queue.chunks.front().unwrap();
    assert_eq!(&chunk.samples[..4], &[2400.0, 2400.0, 2402.0, 2402.0]);

    // Decoded at the old rate while it changed: converted on the way in.
    queue.push(ramp(480, 1.1, 48_000));
    assert_eq!(queue.buffered_frames, 1200 + 240);
    assert_eq!(queue.chunks.back().unwrap().rate, 24_000);
}

/// The bands of what a mixer last played of `source`.
fn bands_of(source: &AudioSource) -> [f32; BANDS] {
    Spectrum::default().bands(&source.heard, source.sample_rate(), 1.0)
}

#[test]
fn what_a_mixer_plays_is_kept_to_look_at_at_any_speed() {
    for speed in [1.0, 2.0] {
        let mixer = Mixer::detached(48_000);
        let source = queued_in(&mixer, 0, true);
        source.speed.store(speed);
        let sine = |at: usize| 0.1 * (at as f32 * std::f32::consts::TAU / 48.0).sin();
        source.push(AudioChunk {
            pts: 0.0,
            samples: (0..24_000).flat_map(|at| [sine(at); 2]).collect(),
            pos: 0,
            rate: 48_000,
            boosted: false,
            pauses: Vec::new(),
        });
        assert_eq!(bands_of(&source), [0.0; BANDS], "none played yet");
        let mut mix = vec![0.0; 4800 * SOURCE_CHANNELS];
        // Its volume, and the master one, are not in what's kept.
        source.volume.store(0.0);
        mixer.set_master_volume(0.0);
        mixer.mix(&mut mix, 0.0, Instant::now());
        assert!(mix.iter().all(|&sample| sample == 0.0));
        let bands = bands_of(&source);
        assert!(
            bands.iter().any(|&band| band > 0.3),
            "at {speed}: {bands:?}"
        );
    }
}

#[test]
fn sound_heard_elsewhere_is_let_go_as_the_clock_passes_it_unheard() {
    let mixer = Mixer::detached(48_000);
    let clock = Arc::new(Clock::new());
    let source = Arc::new(AudioSource::new(
        clock.clone(),
        Arc::new(AtomicU64::new(0)),
        mixer.sample_rate(),
        1.0,
    ));
    mixer.add_source(source.clone());
    source.playing.store(true, Ordering::Relaxed);
    source.elsewhere.store(true, Ordering::Relaxed);
    source.queue.lock().push(ramp(48_000, 0.0, 48_000));
    clock.set(0.25);
    let mut mix = vec![1.0; 960];
    mixer.mix(&mut mix, 0.0, Instant::now());

    assert!(mix.iter().all(|&sample| sample == 0.0), "unheard");
    assert_eq!(source.peak.load(), 0.0);
    assert_eq!(bands_of(&source), [0.0; BANDS]);
    assert_eq!(clock.now(), 0.25, "the clock goes by the sound elsewhere");
    let queue = source.queue.lock();
    assert_eq!(queue.buffered_frames, 36_000, "what played went");
    assert_eq!(queue.read_pts(), Some(0.25));
}

#[test]
fn a_mixer_changes_every_player_to_its_rate() {
    let mixer = Mixer::detached(48_000);
    let source = Arc::new(AudioSource::new(
        Arc::new(Clock::new()),
        Arc::new(AtomicU64::new(0)),
        mixer.sample_rate(),
        1.0,
    ));
    mixer.add_source(source.clone());
    source.queue.lock().push(ramp(4800, 0.0, 48_000));
    mixer.set_sample_rate(44_100);
    assert_eq!(mixer.sample_rate(), 44_100);
    assert_eq!(source.sample_rate(), 44_100);
    assert_eq!(source.queue.lock().buffered_frames, 4410);
}

#[test]
fn a_player_moved_to_another_mixer_plays_at_its_rate() {
    let (here, there) = (Mixer::detached(48_000), Mixer::detached(44_100));
    let source = Arc::new(AudioSource::new(
        Arc::new(Clock::new()),
        Arc::new(AtomicU64::new(0)),
        here.sample_rate(),
        1.0,
    ));
    here.add_source(source.clone());
    source.queue.lock().push(ramp(4800, 0.0, 48_000));

    here.remove_source(&source);
    there.add_source(source.clone());
    assert_eq!(
        source.sample_rate(),
        44_100,
        "what its decoder resamples to"
    );
    assert_eq!(
        source.queue.lock().buffered_frames,
        4410,
        "what it had queued"
    );
    assert_eq!(here.source_count(), 0);
    assert_eq!(there.source_count(), 1);
}

#[test]
fn a_player_twice_as_fast_is_heard_through_its_sound_twice_as_fast() {
    let mixer = Mixer::detached(48_000);
    let source = playing_in(&mixer);
    source.speed.store(2.0);
    // A fiftieth of a second.
    let mut mix = vec![0.0; 960 * SOURCE_CHANNELS];
    let seen = allocations(|| mixer.mix(&mut mix, 0.0, Instant::now()));
    assert_eq!(seen, 0, "the mixer allocated or freed at a speed");
    assert!(mix.iter().any(|&x| x != 0.0), "it's heard");
    let heard = source.queue.lock().read_pts().unwrap();
    assert!((heard - 0.04).abs() < 1e-6, "a twenty-fifth on: {heard}");
    // Back at its own speed, it plays on from there.
    source.speed.store(1.0);
    mixer.mix(&mut mix, 0.0, Instant::now());
    let heard = source.queue.lock().read_pts().unwrap();
    assert!((heard - 0.06).abs() < 1e-6, "a fiftieth further: {heard}");
}

/// A player faster than its own speed whose sound has ended is heard to
/// its end, what the stretch holds counted as queued till then, and then
/// gives no time, so the clock runs on. One whose sound hasn't is heard as
/// far as the stretch can go: what it holds for more is neither heard nor
/// counted, so a stream waiting for more is seen to have run dry.
#[test]
fn a_player_faster_than_its_own_speed_is_heard_to_the_end_of_its_sound() {
    let mixer = Mixer::detached(48_000);
    let ended = playing_in(&mixer);
    let waiting = playing_in(&mixer);
    for source in [&ended, &waiting] {
        source.speed.store(1.5);
    }
    ended.end(0);
    // A fiftieth of a second, three hundredths of the sound.
    let mut mix = vec![0.0; 960 * SOURCE_CHANNELS];
    mixer.mix(&mut mix, 0.0, Instant::now());
    let queued = ended.queue.lock().buffered_seconds();
    assert!((queued - 0.07).abs() < 1e-9, "{queued} s queued");

    // Each alone, for longer than the tenth of a second takes at one and
    // a half times its speed.
    for (source, other) in [(&ended, &waiting), (&waiting, &ended)] {
        other.playing.store(false, Ordering::Relaxed);
        source.playing.store(true, Ordering::Relaxed);
        let mut heard = 960;
        for _ in 0..5 {
            mixer.mix(&mut mix, 0.0, Instant::now());
            let (frames, _) = mix.as_chunks::<SOURCE_CHANNELS>();
            heard += frames.iter().filter(|frame| frame[0] != 0.0).count();
        }
        let queue = source.queue.lock();
        if Arc::ptr_eq(source, &ended) {
            assert!(
                (3200..=3200 + 960).contains(&heard),
                "heard {heard} of 3200"
            );
            assert_eq!(queue.read_pts(), None, "it gives no time");
        } else {
            assert!(heard < 3200, "heard {heard} of what it holds for more");
            assert!(queue.read_pts().is_some(), "it holds the clock for more");
        }
        assert_eq!(queue.buffered_seconds(), 0.0);
    }
}

/// What a player has queued, for which seek, and at what rate, is said
/// without the queue's lock, as the queue has it after each change to it:
/// pushed, played, played faster, ended, passed over while heard
/// elsewhere, converted to another rate, and cleared for a seek.
#[test]
fn whats_queued_is_said_without_the_queues_lock() {
    use crate::tests::read_while_held;
    let mixer = Mixer::detached(48_000);
    let source = playing_in(&mixer);
    let said = || {
        let (serial, seconds) = read_while_held(&source.queue, || source.queued());
        let rate = read_while_held(&source.queue, || source.sample_rate());
        let queue = source.queue.lock();
        let has = (queue.serial, queue.buffered_seconds(), queue.rate);
        assert_eq!((serial, seconds, rate), has);
        seconds
    };
    assert!((said() - 0.1).abs() < 1e-9, "pushed");
    let mut mix = vec![0.0; 1200 * SOURCE_CHANNELS];
    mixer.mix(&mut mix, 0.0, Instant::now());
    assert!((said() - 0.075).abs() < 1e-9, "played");

    source.speed.store(1.5);
    mixer.mix(&mut mix, 0.0, Instant::now());
    let waiting = said();
    source.end(0);
    let ended = said();
    assert!(
        ended > waiting,
        "the stretch's counted, ended: {waiting}, {ended}"
    );
    source.end(7);
    assert_eq!(said(), ended, "another seek's end");

    source.speed.store(1.0);
    source.elsewhere.store(true, Ordering::Relaxed);
    source.clock.set(0.09);
    mixer.mix(&mut mix, 0.0, Instant::now());
    let passed = said();
    assert!(passed < ended, "passed over: {ended}, {passed}");
    source.elsewhere.store(false, Ordering::Relaxed);

    mixer.set_sample_rate(44_100);
    assert!((said() - passed).abs() < 1e-3, "converted");
    assert_eq!(source.sample_rate(), 44_100);

    source.clear(3);
    assert_eq!(source.queued(), (3, 0.0), "cleared for a seek");
    said();
    source.push(ramp(4410, 0.0, 44_100));
    assert!((said() - 0.1).abs() < 1e-9);
}

/// A decoder that counts its rings, its bell taken by another thread as a
/// test says.
#[derive(Default)]
struct Bell {
    rings: AtomicU64,
    taken: AtomicBool,
}

impl Bell {
    fn rings(&self) -> u64 {
        self.rings.load(Ordering::Relaxed)
    }
}

impl Rung for Bell {
    fn ring(&self) {
        self.rings.fetch_add(1, Ordering::Relaxed);
    }

    fn try_ring(&self) -> bool {
        if self.taken.load(Ordering::Relaxed) {
            return false;
        }
        self.ring();
        true
    }
}

/// A player in `mixer` that waits, 2,400 frames queued, and its decoder.
fn belled_in(mixer: &Mixer) -> (Arc<AudioSource>, Arc<Bell>) {
    let bell = Arc::new(Bell::default());
    let source = AudioSource::new(
        Arc::new(Clock::new()),
        Arc::new(AtomicU64::new(0)),
        mixer.sample_rate(),
        1.0,
    );
    let source = Arc::new(source.ringing(bell.clone()));
    mixer.add_source(source.clone());
    source.push(ramp(2400, 0.0, 48_000));
    (source, bell)
}

/// A decoder with all it may queue queued sleeps till it's rung: it's rung
/// as its sound starts to play, to queue more as that's heard.
#[test]
fn set_to_play_it_rings_its_decoder_and_paused_it_does_not() {
    let mixer = Mixer::detached(48_000);
    let (source, bell) = belled_in(&mixer);
    assert_eq!(bell.rings(), 0, "it waits");
    mixer.set_playing(&source, true);
    assert_eq!(bell.rings(), 1);
    mixer.set_playing(&source, false);
    assert_eq!(bell.rings(), 1, "paused");
    mixer.set_playing(&source, true);
    assert_eq!(bell.rings(), 2, "played on");
}

#[test]
fn run_into_it_rings_its_decoder_or_at_a_mix_after_while_its_bell_is_taken() {
    let mut mix = vec![0.0; 1500 * SOURCE_CHANNELS];
    for taken in [false, true] {
        let mixer = Mixer::detached(48_000);
        let first = queued_in(&mixer, 1000, true);
        let (next, bell) = belled_in(&mixer);
        bell.taken.store(taken, Ordering::Relaxed);
        first.finish(0);
        *first.then.lock() = Some(next.clone());
        let seen = allocations(|| mixer.mix(&mut mix, 0.0, Instant::now()));
        assert_eq!(seen, 0, "the mixer allocated or freed");
        assert_eq!(heard(&mix, 1499), 499.0, "heard all the same");
        assert_eq!(bell.rings(), u64::from(!taken));
        // Its bell let go of, it's rung at the next mix, and once.
        bell.taken.store(false, Ordering::Relaxed);
        for _ in 0..2 {
            mixer.mix(&mut mix, 0.0, Instant::now());
            assert_eq!(bell.rings(), 1);
        }
    }
}

/// A player's sound, none queued, at 48 kHz, its clock running on the
/// time given with it, which the test steps.
fn on_a_time() -> (AudioSource, Time) {
    let time = Time::stepped(Instant::now());
    let clock = Arc::new(Clock::on(time.clone()));
    clock.start();
    let source = AudioSource::new(clock, Arc::new(AtomicU64::new(0)), 48_000, 1.0);
    (source, time)
}

/// Where the clock of `source` is, to the millisecond.
fn at(source: &AudioSource) -> f64 {
    (source.clock.now() * 1000.0).round() / 1000.0
}

/// With no more sound to hear, the clock, which says where its player is,
/// holds at the end of what there was: it doesn't run on in silence. Once
/// more comes, it goes on from there.
#[test]
fn its_clock_runs_no_further_than_the_sound_queued_and_on_as_more_comes() {
    let (source, time) = on_a_time();
    source.push(ramp(4800, 0.0, 48_000));
    time.step(Duration::from_millis(50));
    assert_eq!(at(&source), 0.05);
    time.step(Duration::from_secs(1));
    assert_eq!(at(&source), 0.1, "no more to hear");
    source.push(ramp(4800, 0.1, 48_000));
    assert_eq!(at(&source), 0.1, "from there");
    time.step(Duration::from_millis(50));
    assert_eq!(at(&source), 0.15);
    // The sound over, its picture plays on.
    source.end(0);
    time.step(Duration::from_secs(1));
    assert_eq!(at(&source), 1.15);
}

/// Heard later than its picture, or before it, the clock, which the
/// picture goes by, runs as much further than the sound, or less far.
#[test]
fn its_clock_runs_as_far_as_its_sound_is_heard_late_or_early() {
    for (delay, until) in [(0.25, 0.35), (-0.05, 0.05)] {
        let (source, time) = on_a_time();
        source.push(ramp(4800, 0.0, 48_000));
        source.set_delay(delay);
        time.step(Duration::from_secs(1));
        assert_eq!(at(&source), until, "{delay} s late");
    }
}

/// Heard on a device, which its clock follows, it isn't held by what is
/// queued here; heard here again, it is.
#[test]
fn its_clock_is_not_held_by_the_sound_here_while_it_is_heard_elsewhere() {
    let (source, time) = on_a_time();
    source.push(ramp(4800, 0.0, 48_000));
    source.set_elsewhere(true);
    time.step(Duration::from_secs(1));
    assert_eq!(at(&source), 1.0);
    source.set_elsewhere(false);
    time.step(Duration::from_secs(1));
    assert_eq!(at(&source), 1.0, "held where it is");
}

/// What's queued for the seek before doesn't hold the clock of the seek
/// after it; what's queued for that one does.
#[test]
fn its_clock_is_held_by_the_sound_of_its_latest_seek_alone() {
    let (source, time) = on_a_time();
    source.push(ramp(4800, 0.0, 48_000));
    source.serial.store(1, Ordering::Relaxed);
    source.clear(1);
    source.clock.set(5.0);
    source.push(ramp(4800, 5.0, 48_000));
    source.serial.store(2, Ordering::Relaxed);
    // Late, from a decoder yet to see the seek.
    source.push(ramp(4800, 5.1, 48_000));
    source.clock.set(3.0);
    source.clear(2);
    source.push(ramp(4800, 3.0, 48_000));
    time.step(Duration::from_secs(4));
    assert_eq!(at(&source), 3.1);
}

/// `frames` of stereo from `first` on, each frame's samples its index but too
/// quiet to be limited.
fn quiet(first: usize, frames: usize) -> AudioChunk {
    AudioChunk {
        pts: first as f64 / 48_000.0,
        samples: (first..first + frames)
            .flat_map(|i| [quiet_at(i); 2])
            .collect(),
        pos: 0,
        rate: 48_000,
        boosted: false,
        pauses: Vec::new(),
    }
}

fn quiet_at(index: usize) -> f32 {
    index as f32 / 65_536.0
}

/// As `queued_in`, but what's queued is `quiet`, at `volume`.
fn quiet_in(mixer: &Mixer, frames: usize, playing: bool, volume: f32) -> Arc<AudioSource> {
    let source = queued_in(mixer, 0, playing);
    source.volume.store(volume);
    source.push(quiet(0, frames));
    source
}

#[test]
fn above_full_volume_its_heard_louder_and_never_past_full_scale() {
    let mixer = Mixer::detached(48_000);
    let source = queued_in(&mixer, 0, true);
    source.volume.store(2.0);
    // A tone as loud as sound can be, after a quiet one.
    let tone = |at: usize| (at as f32 * std::f32::consts::TAU / 48.0).sin();
    source.push(AudioChunk {
        pts: 0.0,
        samples: (0..24_000)
            .flat_map(|at| [tone(at) * if at < 9600 { 0.2 } else { 1.0 }; 2])
            .collect(),
        pos: 0,
        rate: 48_000,
        boosted: false,
        pauses: Vec::new(),
    });
    let mut mix = vec![0.0; 512 * SOURCE_CHANNELS];
    let mut sound = Vec::new();
    for _ in 0..40 {
        let seen = allocations(|| mixer.mix(&mut mix, 0.0, Instant::now()));
        assert_eq!(seen, 0, "the mixer allocated or freed");
        sound.extend_from_slice(&mix);
        assert!(
            source.peak.load() <= 1.0,
            "the meter shows no more than full"
        );
    }
    let loudest = |part: &[f32]| part.iter().fold(0.0f32, |most, x| most.max(x.abs()));
    let quiet = loudest(&sound[..9000 * SOURCE_CHANNELS]);
    assert!((quiet - 0.4).abs() < 1e-3, "twice as loud: {quiet}");
    let loud = loudest(&sound[9600 * SOURCE_CHANNELS..]);
    assert!((0.95..=1.0).contains(&loud), "{loud}");
}

#[test]
fn turned_above_full_and_back_no_sound_is_lost_or_late() {
    let mixer = Mixer::detached(48_000);
    let source = quiet_in(&mixer, 24_000, true, 1.0);
    let mut mix = vec![0.0; 480 * SOURCE_CHANNELS];
    let now = Instant::now();
    for round in 0..45 {
        // Loud from the 10th mix to the 20th.
        let volume = if (10..20).contains(&round) { 2.0 } else { 1.0 };
        source.volume.store(volume);
        let start = round * 480;
        // What's heard next, whatever it holds.
        let pts = source.queue.lock().read_pts().unwrap();
        assert!((pts - start as f64 / 48_000.0).abs() < 1e-9, "{pts}");
        let seen = allocations(|| mixer.mix(&mut mix, 0.0, now));
        assert_eq!(seen, 0, "the mixer allocated or freed");
        for frame in 0..480 {
            let whole = quiet_at(start + frame);
            let is = heard(&mix, frame);
            // On its way from one volume to the other for a fiftieth of a
            // second.
            match round {
                10..12 | 20..23 => assert!((whole..=whole * 2.0).contains(&is)),
                12..20 => assert_eq!(is, whole * 2.0, "{round}: {frame}"),
                _ => assert_eq!(is, whole, "{round}: {frame}"),
            }
        }
    }
    assert_eq!(source.queue.lock().chain.held(), 0);
}

#[test]
fn above_full_volume_a_files_last_sound_is_heard_and_the_next_straight_after() {
    for (frames, chained_next) in [(1000, true), (1000, false), (960, true), (1200, true)] {
        let mixer = Mixer::detached(48_000);
        let first = quiet_in(&mixer, frames, true, 2.0);
        let volume = if chained_next { 2.0 } else { 0.5 };
        let next = quiet_in(&mixer, 24_000, false, volume);
        first.finish(0);
        *first.then.lock() = Some(next.clone());
        let mut mix = vec![0.0; 480 * SOURCE_CHANNELS];
        let mut sound = Vec::new();
        for _ in 0..10 {
            let seen = allocations(|| mixer.mix(&mut mix, 0.0, Instant::now()));
            assert_eq!(seen, 0, "the mixer allocated or freed");
            sound.extend((0..480).map(|frame| heard(&mix, frame)));
        }
        for (at, sample) in sound[..frames].iter().enumerate() {
            assert_eq!(*sample, quiet_at(at) * 2.0, "{at}");
        }
        assert!(next.started_by_previous.load(Ordering::Relaxed));
        // From its own volume on, once it's there: a fiftieth of a second.
        for (at, sample) in sound[frames..].iter().enumerate() {
            let whole = quiet_at(at);
            if chained_next || at >= 960 {
                assert_eq!(*sample, whole * volume, "{at}");
            } else {
                assert!((whole * 0.5..=whole * 2.0).contains(sample), "{at}");
            }
        }
    }
}

#[test]
fn a_seek_or_a_frame_step_lets_go_of_what_the_effects_hold() {
    let mixer = Mixer::detached(48_000);
    let source = quiet_in(&mixer, 6000, true, 2.0);
    let mut mix = vec![0.0; 480 * SOURCE_CHANNELS];
    mixer.mix(&mut mix, 0.0, Instant::now());
    assert!(source.queue.lock().chain.held() > 0);
    source.serial.store(1, Ordering::Release);
    source.clear(1);
    source.push(quiet(18_000, 6000));
    mixer.mix(&mut mix, 0.0, Instant::now());
    assert_eq!(heard(&mix, 0), quiet_at(18_000) * 2.0);
    assert_eq!(heard(&mix, 479), quiet_at(18_479) * 2.0);

    source.pass_over(0.4375);
    // Where it stepped to, but for a frame's rounding.
    let frame = (queued_from(&source).0.unwrap() * 48_000.0).round() as usize;
    assert!((20_999..=21_000).contains(&frame), "{frame}");
    mixer.mix(&mut mix, 0.0, Instant::now());
    assert_eq!(heard(&mix, 0), quiet_at(frame) * 2.0);
}

#[test]
fn a_stream_run_dry_says_so_above_full_volume_too_and_loses_nothing() {
    let mixer = Mixer::detached(48_000);
    let source = quiet_in(&mixer, 1000, true, 2.0);
    let mut mix = vec![0.0; 2000 * SOURCE_CHANNELS];
    mixer.mix(&mut mix, 0.0, Instant::now());
    assert_eq!(source.queued(), (0, 0.0), "nothing it can play on with");
    let played = mix.iter().rposition(|&sample| sample != 0.0).unwrap() / SOURCE_CHANNELS + 1;
    assert!((700..1000).contains(&played), "{played}");
    let at = source.queue.lock().read_pts().unwrap();
    assert!((at - played as f64 / 48_000.0).abs() < 1e-9, "{at}");
    // More comes: it goes on from the frame it stopped at.
    source.push(quiet(1000, 3000));
    mixer.mix(&mut mix, 0.0, Instant::now());
    for frame in 0..2000 {
        assert_eq!(heard(&mix, frame), quiet_at(played + frame) * 2.0);
    }
    // None comes any more: it's heard to its end.
    source.end(0);
    mixer.mix(&mut mix, 0.0, Instant::now());
    let left = 4000 - played - 2000;
    assert_eq!(heard(&mix, left - 1), quiet_at(3999) * 2.0);
    assert_eq!(heard(&mix, left), 0.0);
    assert_eq!(source.queue.lock().read_pts(), None);
}

#[test]
fn muted_above_full_volume_its_silent_and_comes_back_as_loud() {
    let mixer = Mixer::detached(48_000);
    let source = quiet_in(&mixer, 24_000, true, 2.0);
    let mut mix = vec![0.0; 4800 * SOURCE_CHANNELS];
    mixer.mix(&mut mix, 0.0, Instant::now());
    source.muted.store(true, Ordering::Relaxed);
    mixer.mix(&mut mix, 0.0, Instant::now());
    // What it held is heard, and then it goes quiet.
    assert!(mix[1200 * SOURCE_CHANNELS..].iter().all(|&x| x == 0.0));
    source.muted.store(false, Ordering::Relaxed);
    mixer.mix(&mut mix, 0.0, Instant::now());
    assert_eq!(heard(&mix, 4799), quiet_at(3 * 4800 - 1) * 2.0);
}

#[test]
fn turned_above_full_and_back_loud_sound_has_no_step() {
    let mixer = Mixer::detached(48_000);
    let source = queued_in(&mixer, 0, true);
    source.push(AudioChunk {
        samples: vec![0.8; 96_000 * SOURCE_CHANNELS],
        ..quiet(0, 0)
    });
    let mut mix = vec![0.0; 480 * SOURCE_CHANNELS];
    let mut sound: Vec<f32> = Vec::new();
    // Half as loud, twice as loud, which the limiter turns down, and back.
    for (volume, rounds, is) in [(0.5, 10, 0.4), (2.0, 30, 1.0), (0.5, 100, 0.4)] {
        source.volume.store(volume);
        for _ in 0..rounds {
            mixer.mix(&mut mix, 0.0, Instant::now());
            sound.extend((0..480).map(|frame| heard(&mix, frame)));
        }
        let last = *sound.last().unwrap();
        assert!((last - is).abs() < 1e-3, "{volume}: {last}");
    }
    for (at, pair) in sound.windows(2).enumerate() {
        let step = (pair[1] - pair[0]).abs();
        assert!(step < 0.01, "{at}: {pair:?}");
    }
}

#[test]
fn after_a_loud_file_the_next_ones_quiet_sound_comes_up_slowly() {
    let mixer = Mixer::detached(48_000);
    let steady = |level: f32, frames: usize, playing: bool| {
        let source = queued_in(&mixer, 0, playing);
        source.volume.store(2.0);
        source.push(AudioChunk {
            samples: vec![level; frames * SOURCE_CHANNELS],
            ..quiet(0, 0)
        });
        source
    };
    let first = steady(1.0, 960, true);
    let next = steady(0.1, 48_000, false);
    first.finish(0);
    *first.then.lock() = Some(next);
    let mut mix = vec![0.0; 9600 * SOURCE_CHANNELS];
    mixer.mix(&mut mix, 0.0, Instant::now());
    let at = |frame: usize| heard(&mix, frame);
    assert!((0.99..=1.0).contains(&at(959)), "{}", at(959));
    // Turned down half as the loud sound was, and most of the way up again
    // after a tenth of a second.
    assert!((0.1..0.12).contains(&at(960)), "{}", at(960));
    assert!((0.15..0.19).contains(&at(960 + 4800)), "{}", at(5760));
}

#[test]
fn the_time_is_that_of_the_sound_heard_whatever_the_effects_hold() {
    let mixer = Mixer::detached(48_000);
    let source = quiet_in(&mixer, 960, true, 2.0);
    // The media goes on ten seconds later.
    source.push(AudioChunk {
        pts: 10.0,
        ..quiet(960, 6000)
    });
    let mut mix = vec![0.0; 64 * SOURCE_CHANNELS];
    for round in 1..60_u32 {
        mixer.mix(&mut mix, 0.0, Instant::now());
        let at = source.queue.lock().read_pts().unwrap();
        let played = f64::from(round) * 64.0 / 48_000.0;
        // Of the frames it holds from before, only the time isn't told.
        let ahead = 240.0 / 48_000.0;
        if played < 0.02 - ahead {
            assert!((at - played).abs() < 1e-9, "{round}: {at}");
        } else {
            let want = played - 0.02 + 10.0;
            assert!((at - want).abs() < 1e-9, "{round}: {at}, not {want}");
        }
    }
}

#[test]
fn what_the_effects_hold_counts_at_the_speed_it_plays_at() {
    let mixer = Mixer::detached(48_000);
    let source = quiet_in(&mixer, 24_000, true, 2.0);
    source.speed.store(2.0);
    let mut mix = vec![0.0; 480 * SOURCE_CHANNELS];
    for _ in 0..10 {
        mixer.mix(&mut mix, 0.0, Instant::now());
    }
    let queue = source.queue.lock();
    let held = queue.next_pts().unwrap() - queue.read_pts().unwrap();
    assert_eq!(queue.chain.held(), 240);
    assert!((held - 2.0 * 240.0 / 48_000.0).abs() < 1e-9, "{held}");
}

#[test]
fn sound_the_effects_hold_at_the_end_is_still_to_play() {
    let mixer = Mixer::detached(48_000);
    let source = quiet_in(&mixer, 1200, true, 2.0);
    source.end(0);
    // It takes all there is, and holds the last of it.
    let mut mix = vec![0.0; 960 * SOURCE_CHANNELS];
    mixer.mix(&mut mix, 0.0, Instant::now());
    let left = source.queue.lock().buffered_seconds();
    assert!((left - 240.0 / 48_000.0).abs() < 1e-9, "{left}");
    mixer.mix(&mut mix, 0.0, Instant::now());
    assert_eq!(heard(&mix, 239), quiet_at(1199) * 2.0);
    assert_eq!(source.queue.lock().buffered_seconds(), 0.0);
}

#[test]
fn at_a_new_rate_the_effects_start_anew() {
    let mixer = Mixer::detached(48_000);
    let source = quiet_in(&mixer, 24_000, true, 2.0);
    let mut mix = vec![0.0; 480 * SOURCE_CHANNELS];
    mixer.mix(&mut mix, 0.0, Instant::now());
    let mut queue = source.queue.lock();
    assert_eq!((queue.chain.held(), queue.chain.wants(1)), (240, 1));
    queue.set_rate(96_000);
    // It looks as far ahead, which is twice the frames.
    assert_eq!((queue.chain.held(), queue.chain.wants(256)), (0, 256));
    let feed = [0.0; 256 * SOURCE_CHANNELS];
    queue.chain.feed(&feed, &Shape::default());
    assert_eq!(queue.chain.wants(1), 1 + 480 - 256);
}

/// No effect on.
const NONE: Effects = Effects {
    night_mode: false,
    dialogue_boost: false,
    same_loudness: false,
    equalizer: Equalizer {
        on: false,
        bands: Bands::FLAT,
    },
    skip_silence: false,
};

const NIGHT: Effects = Effects {
    night_mode: true,
    ..NONE
};

/// `mixes` mixes of 480 frames of a tone at `level`, before each of which
/// `source`, whose tone is all queued, is given to `before`.
fn tone_heard(level: f32, mixes: usize, before: impl Fn(usize, &AudioSource)) -> Vec<f32> {
    let mixer = Mixer::detached(48_000);
    let source = queued_in(&mixer, 0, true);
    // More than is heard, for what the chain looks ahead at.
    let frames = (mixes + 2) * 480;
    source.push(AudioChunk {
        pts: 0.0,
        samples: (0..frames).flat_map(|at| [tone_at(at, level); 2]).collect(),
        pos: 0,
        rate: 48_000,
        boosted: false,
        pauses: Vec::new(),
    });
    let mut heard = Vec::new();
    for index in 0..mixes {
        before(index, &source);
        let mut mix = vec![0.0; 480 * SOURCE_CHANNELS];
        mixer.mix(&mut mix, 0.0, Instant::now());
        heard.extend(mix.iter().step_by(SOURCE_CHANNELS));
    }
    heard
}

/// The `at`th sample of a tone of 1 kHz at `level`, which is loudest where a
/// mix starts, so that a gain that jumps there is heard.
fn tone_at(at: usize, level: f32) -> f32 {
    level * (std::f32::consts::TAU * (at % 48) as f32 / 48.0).cos()
}

fn loudest(sound: &[f32]) -> f32 {
    sound
        .iter()
        .fold(0.0, |most, sample| sample.abs().max(most))
}

#[test]
fn night_mode_turns_loud_sound_down_and_quiet_sound_up() {
    let night = |level| {
        let heard = tone_heard(level, 100, |_, source| source.set_effects(NIGHT));
        // Once it follows the sound.
        loudest(&heard[24_000..])
    };
    let (loud, quiet) = (night(0.9), night(0.01));
    assert!(loud < 0.6, "{loud} of 0.9");
    assert!(quiet > 0.03, "{quiet} of 0.01");
}

/// Turned on and off while it plays, it comes and goes without a click, and
/// once it's gone the sound is as it was, sample for sample.
#[test]
fn night_mode_comes_and_goes_without_a_click() {
    let heard = tone_heard(0.02, 250, |index, source| {
        source.set_effects(if (50..150).contains(&index) {
            NIGHT
        } else {
            Effects::default()
        });
    });
    let plain = tone_heard(0.02, 250, |_, _| {});
    assert_eq!(heard[..50 * 480], plain[..50 * 480]);
    assert!(loudest(&heard[140 * 480..150 * 480]) > 0.06);
    // At its loudest, the tone itself moves this far from sample to sample.
    let most = 0.09 * std::f32::consts::TAU / 48.0;
    for (at, pair) in heard.windows(2).enumerate() {
        let step = (pair[1] - pair[0]).abs();
        assert!(step < most, "a click of {step} at {at}");
    }
    assert_eq!(heard[200 * 480..], plain[200 * 480..]);
}

/// The equalizer, on or off, its band at 1 kHz with this gain.
fn equalized(on: bool, gain: f32) -> Effects {
    let bands = Bands::FLAT.with_gain(5, gain);
    Effects {
        equalizer: Equalizer { on, bands },
        ..NONE
    }
}

/// Its bands are heard while it's on, coming and going without a click, and
/// off, it leaves the sound as it was, sample for sample.
#[test]
fn the_equalizer_comes_and_goes_without_a_click() {
    let heard = tone_heard(0.2, 150, |index, source| {
        source.set_effects(equalized((50..100).contains(&index), 6.0));
    });
    let plain = tone_heard(0.2, 150, |_, _| {});
    assert_eq!(heard[..50 * 480], plain[..50 * 480]);
    let on = loudest(&heard[80 * 480..100 * 480]);
    assert!((on - 0.2 * 10.0_f32.powf(6.0 / 20.0)).abs() < 0.001, "{on}");
    let most = 0.42 * std::f32::consts::TAU / 48.0;
    for (at, pair) in heard.windows(2).enumerate() {
        let step = (pair[1] - pair[0]).abs();
        assert!(step < most, "a click of {step} at {at}");
    }
    assert_eq!(heard[120 * 480..], plain[120 * 480..]);
}

/// A band turned up as far as it goes is limited, and the mixer turns it on
/// without allocating.
#[test]
fn what_the_equalizer_makes_too_loud_is_limited() {
    let heard = tone_heard(0.9, 20, |_, source| {
        source.set_effects(equalized(true, 12.0));
    });
    let most = loudest(&heard);
    assert!((0.9..=1.0).contains(&most), "{most}");

    let mixer = Mixer::detached(48_000);
    let source = quiet_in(&mixer, 4800, true, 1.0);
    source.set_effects(equalized(true, 12.0));
    let mut mix = vec![0.0; 480 * SOURCE_CHANNELS];
    let seen = allocations(|| mixer.mix(&mut mix, 0.0, Instant::now()));
    assert_eq!(seen, 0, "the mixer allocated or freed");
}

/// The mixer doesn't wait for whoever sets the effects: it plays on with those
/// it knows.
#[test]
fn sound_plays_on_while_its_effects_are_held() {
    let mixer = Mixer::detached(48_000);
    let source = quiet_in(&mixer, 4800, true, 1.0);
    let held = source.effects.lock();
    let mut mix = vec![0.0; 480 * SOURCE_CHANNELS];
    mixer.mix(&mut mix, 0.0, Instant::now());
    drop(held);
    assert_eq!(heard(&mix, 479), quiet_at(479));
}

/// Boosted sound resampled for another output is limited still.
#[test]
fn boosted_sound_is_limited_after_the_outputs_rate_changes() {
    let mut queue = AudioQueue::new(48_000);
    queue.push(AudioChunk {
        samples: vec![1.6; 4800 * SOURCE_CHANNELS],
        boosted: true,
        ..quiet(0, 0)
    });
    queue.set_rate(44_100);
    assert!(queue.shape(1.0).too_loud);
    queue.push(AudioChunk {
        boosted: false,
        ..quiet(0, 4800)
    });
    queue.skip_to(0.1);
    assert!(!queue.shape(1.0).too_loud, "it was passed over");
}

/// What the dialogue boost made too loud is within full scale once it's heard,
/// at 100% too, and what follows it is as it was.
#[test]
fn boosted_sound_is_limited_at_any_volume() {
    for volume in [0.9, 1.0, 2.0] {
        let mixer = Mixer::detached(48_000);
        let source = queued_in(&mixer, 0, true);
        source.volume.store(volume);
        source.push(AudioChunk {
            samples: vec![1.6; 4800 * SOURCE_CHANNELS],
            boosted: true,
            ..quiet(0, 0)
        });
        source.push(quiet(4800, 57_600));
        let mut mix = vec![0.0; 4800 * SOURCE_CHANNELS];
        mixer.mix(&mut mix, 0.0, Instant::now());
        let most = loudest(&mix);
        assert!(most <= 1.0, "{most} at {volume}");
        assert_eq!(source.peak.load(), 1.0, "as the meter shows it");
        assert!(most > 0.95, "only {most} at {volume}");
        if volume > 1.0 {
            continue;
        }
        for _ in 0..11 {
            mix.fill(0.0);
            mixer.mix(&mut mix, 0.0, Instant::now());
        }
        assert_eq!(heard(&mix, 4799), quiet_at(57_599) * volume);
        assert_eq!(source.queue.lock().chain.held(), 0);
    }
}

/// The same loudness for every file, on.
const SAME: Effects = Effects {
    same_loudness: true,
    ..NONE
};

#[test]
fn a_file_is_brought_to_the_loudness_of_others_from_its_first_sample() {
    let plain = tone_heard(0.2, 10, |_, _| {});
    let at = |loudness, effects| {
        tone_heard(0.2, 10, |_, source| {
            source.set_loudness(loudness);
            source.set_effects(effects);
        })
    };
    let times = |gain: f32| -> Vec<f32> { plain.iter().map(|sample| sample * gain).collect() };
    for (is, gain) in [
        (at(Some(-8.0), SAME), loudness_gain(-8.0)),
        (at(Some(-24.0), SAME), loudness_gain(-24.0)),
        (at(None, SAME), 1.0),
        (at(Some(-8.0), Effects::default()), 1.0),
    ] {
        for (at, (is, want)) in is.iter().zip(times(gain)).enumerate() {
            assert!((is - want).abs() < 1e-6, "{at}: {is}, not {want}");
        }
    }
}

/// Measured while it plays, a file gets to its loudness slowly, without a
/// click, and then plays without the chain again.
#[test]
fn a_loudness_found_while_it_plays_comes_without_a_click() {
    let heard = tone_heard(0.4, 150, |index, source| {
        source.set_effects(SAME);
        source.set_loudness((index >= 50).then_some(-8.0));
        if index == 149 {
            assert_eq!(source.queue.lock().chain.held(), 0);
        }
    });
    let plain = tone_heard(0.4, 150, |_, _| {});
    assert_eq!(heard[..50 * 480], plain[..50 * 480]);
    assert!(loudest(&heard[60 * 480..62 * 480]) > 0.3, "on its way");
    let gain = loudness_gain(-8.0);
    for at in 110 * 480..150 * 480 {
        assert!((heard[at] - plain[at] * gain).abs() < 1e-6, "at {at}");
    }
    let most = 0.42 * std::f32::consts::TAU / 48.0;
    for (at, pair) in heard.windows(2).enumerate() {
        let step = (pair[1] - pair[0]).abs();
        assert!(step < most, "a click of {step} at {at}");
    }
}

/// The next file, run into, gets to its own loudness soon, without a click and
/// without the mixer allocating.
#[test]
fn a_file_run_into_gets_to_its_own_loudness() {
    let mixer = Mixer::detached(48_000);
    let of = |frames: usize, loudness, playing| {
        let source = queued_in(&mixer, 0, playing);
        source.push(AudioChunk {
            samples: vec![0.2; frames * SOURCE_CHANNELS],
            ..quiet(0, 0)
        });
        source.set_effects(SAME);
        source.set_loudness(Some(loudness));
        source
    };
    let (first, next) = (of(1000, -8.0, true), of(9600, -18.0, false));
    first.finish(0);
    *first.then.lock() = Some(next.clone());
    let mut mix = vec![0.0; 4800 * SOURCE_CHANNELS];
    let seen = allocations(|| mixer.mix(&mut mix, 0.0, Instant::now()));
    assert_eq!(seen, 0, "the mixer allocated or freed");
    let quieter = 0.2 * loudness_gain(-8.0);
    assert_eq!(heard(&mix, 999), quieter);
    assert!((heard(&mix, 1000) - quieter).abs() < 0.001);
    assert_eq!(heard(&mix, 1000 + 2500), 0.2, "in a twentieth of a second");
    for frame in 1..4800 {
        let step = (heard(&mix, frame) - heard(&mix, frame - 1)).abs();
        assert!(step < 0.001, "a click of {step} at {frame}");
    }
}

#[test]
fn the_meter_shows_the_level_at_the_loudness_its_heard() {
    for (loudness, level) in [(-8.0, 0.5 * loudness_gain(-8.0)), (-30.0, 1.0)] {
        let mixer = Mixer::detached(48_000);
        let source = queued_in(&mixer, 0, true);
        source.push(AudioChunk {
            samples: vec![0.5; 4800 * SOURCE_CHANNELS],
            ..quiet(0, 0)
        });
        source.set_effects(SAME);
        source.set_loudness(Some(loudness));
        let mut mix = vec![0.0; 480 * SOURCE_CHANNELS];
        mixer.mix(&mut mix, 0.0, Instant::now());
        assert_eq!(source.peak.load(), level);
    }
}

/// Skip silence, on.
const SKIPS: Effects = Effects {
    skip_silence: true,
    ..NONE
};

/// As one mix of a `Playing` was made.
struct Mixed {
    /// Where the sound was, as it started.
    from: f64,
    /// Where the player's clock was then, and how fast it ran.
    clock: (f64, f64),
}

/// A player whose sound is all queued, its clock running on a time that is
/// stepped on as it's mixed.
struct Playing {
    mixer: Arc<Mixer>,
    source: Arc<AudioSource>,
    time: Time,
    latency: f64,
    /// How many frames are mixed at a time.
    frames: usize,
    /// What was heard, and how each mix was made.
    heard: Vec<f32>,
    mixed: Vec<Mixed>,
}

impl Playing {
    /// Each of `parts` for so many seconds, a tone or silence, in chunks as a
    /// decoder queues them, with the pauses it finds. It is heard `latency`
    /// seconds after it's mixed.
    fn of(parts: &[(f64, bool)], latency: f64) -> Self {
        let mixer = Mixer::detached(48_000);
        let (source, time) = on_a_time();
        let source = Arc::new(source);
        mixer.add_source(source.clone());
        source.clock.set(-latency);
        source.set_playing(true);
        let level = parts.iter().flat_map(|&(seconds, sounds)| {
            let level = if sounds { 0.2 } else { 0.0 };
            std::iter::repeat_n(level, (seconds * 48_000.0) as usize)
        });
        let sound: Vec<f32> = (level.enumerate())
            .flat_map(|(at, level)| [tone_at(at, level); 2])
            .collect();
        let mut finder = effects::Pauses::new();
        for (index, samples) in sound.chunks(1024 * SOURCE_CHANNELS).enumerate() {
            let pts = (index * 1024) as f64 / 48_000.0;
            source.push(AudioChunk {
                pts,
                samples: samples.to_vec(),
                pos: 0,
                rate: 48_000,
                boosted: false,
                pauses: finder.hear(pts, samples, 48_000),
            });
        }
        source.finish(0);
        Self {
            mixer,
            source,
            time,
            latency,
            frames: 480,
            heard: Vec::new(),
            mixed: Vec::new(),
        }
    }

    /// Where the sound is that is mixed next, if there's more.
    fn from(&self) -> Option<f64> {
        self.source.queue.lock().read_pts()
    }

    fn mix(&mut self) {
        let from = self.from();
        let mut mix = vec![0.0; self.frames * SOURCE_CHANNELS];
        self.mixer.mix(&mut mix, self.latency, self.time.now());
        self.heard.extend(mix.iter().step_by(SOURCE_CHANNELS));
        let clock = &self.source.clock;
        self.mixed.extend(from.map(|from| Mixed {
            from,
            clock: (clock.now(), clock.pace()),
        }));
        let took = self.frames as f64 / 48_000.0;
        self.time.step(Duration::from_secs_f64(took));
    }

    /// To the end of its sound.
    fn mix_on(&mut self) {
        while self.from().is_some() {
            self.mix();
        }
    }

    /// For how many hundredths of a second the tone was heard.
    fn sounded(&self) -> usize {
        let parts = self.heard.chunks(480);
        parts.filter(|part| loudest(part) > 0.1).count()
    }
}

/// A tone, a pause of two seconds, and the tone again.
const PAUSE: [(f64, bool); 3] = [(1.0, true), (2.0, false), (1.0, true)];

/// The pause is over in a quarter of its time, but for a moment at either end,
/// and the sound around it plays as it is.
#[test]
fn a_pause_plays_faster_and_the_sound_around_it_as_it_is() {
    let mut playing = Playing::of(&PAUSE, 0.0);
    playing.source.set_effects(SKIPS);
    playing.mix_on();
    let took = playing.mixed.len() as f64 / 100.0;
    assert!((took - (4.0 - 1.7 * 0.75)).abs() < 0.03, "{took} s");
    let sounded = playing.sounded();
    assert!((200..=202).contains(&sounded), "{sounded} hundredths");
    let plain = tone_heard(0.2, 100, |_, _| {});
    assert_eq!(playing.heard[..48_000], plain[..]);
    let most = 0.21 * std::f32::consts::TAU / 48.0;
    // The tone itself starts and ends with a step.
    let steps = playing
        .heard
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs());
    assert_eq!(steps.filter(|&step| step > most).count(), 2, "a click");

    for pair in playing.mixed.windows(2) {
        let speed = (pair[1].from - pair[0].from) * 100.0;
        let want = match pair[0].from {
            from if from > 1.2 && from < 2.75 => 4.0,
            from if from < 1.13 || from > 2.86 => 1.0,
            _ => continue,
        };
        assert!((speed - want).abs() < 1e-6, "{speed} at {}", pair[0].from);
    }
}

#[test]
fn a_pause_plays_as_long_as_it_is_while_its_not_to_be_skipped() {
    let mut playing = Playing::of(&PAUSE, 0.0);
    playing.mix_on();
    assert_eq!(playing.mixed.len(), 400);
    let mut plain = tone_heard(0.2, 400, |_, _| {});
    plain[48_000..3 * 48_000].fill(0.0);
    assert_eq!(playing.heard, plain);
}

/// The picture goes by the clock. An output that plays the sound later, as a
/// wireless speaker does, hears a pause later too.
#[test]
fn the_clock_runs_as_fast_as_what_is_heard() {
    for latency in [0.0, 0.1, 2.0] {
        // Long enough for its pause to be heard before it's all given.
        let sound = [(1.0, true), (2.0, false), (3.0, true)];
        let mut playing = Playing::of(&sound, latency);
        playing.source.set_effects(SKIPS);
        playing.mix_on();
        let ago = (latency * 100.0) as usize;
        let mut fast = 0;
        for (now, then) in playing.mixed[ago..].iter().zip(&playing.mixed) {
            let (at, rate) = now.clock;
            let off = at - then.from;
            // By no more than a pause plays in one mix.
            assert!(off.abs() < 0.04, "{off} s off at {at}, {latency} s later");
            fast += usize::from(rate == 4.0);
        }
        assert!((40..45).contains(&fast), "{fast} times, {latency} s later");
        // Its sound over, the picture goes on at its own speed.
        playing.mix();
        assert_eq!(playing.source.clock.pace(), 1.0);
    }
}

/// Played faster by the user, a pause is no slower than the rest.
#[test]
fn a_pause_is_as_fast_as_can_be_at_any_speed() {
    for (speed, took) in [
        (0.5, 2.0 * 2.3 + 1.7 / 4.0),
        (2.0, 2.3 / 2.0 + 1.7 / 4.0),
        (4.0, 1.0),
    ] {
        let mut playing = Playing::of(&PAUSE, 0.0);
        playing.source.set_effects(SKIPS);
        playing.source.speed.store(speed);
        playing.mix_on();
        let is = playing.mixed.len() as f64 / 100.0;
        assert!((is - took).abs() < 0.05, "{is} s, not {took}, at {speed}");
        assert_eq!(playing.mixed.last().unwrap().clock.1, f64::from(speed));
    }
}

/// Turned on in the middle of a pause, the rest of it is faster, and turned
/// off, as slow again, both at once.
#[test]
fn it_turns_on_and_off_in_a_pause() {
    let mut playing = Playing::of(&PAUSE, 0.0);
    for (effects, mixes) in [(NONE, 150), (SKIPS, 20), (NONE, 1)] {
        playing.source.set_effects(effects);
        for _ in 0..mixes {
            playing.mix();
        }
    }
    let at = |mix: usize| playing.mixed[mix].from;
    assert!((at(150) - 1.5).abs() < 1e-6);
    assert!((at(170) - 2.3).abs() < 0.021, "{}", at(170));
    playing.mix_on();
    let took = playing.mixed.len() as f64 / 100.0;
    assert!((took - 3.4).abs() < 0.021, "{took} s");
}

/// The mixer goes through a pause without allocating.
#[test]
fn a_pause_is_skipped_without_allocating() {
    let playing = Playing::of(&PAUSE, 0.0);
    playing.source.set_effects(SKIPS);
    let mut mix = vec![0.0; 480 * SOURCE_CHANNELS];
    let seen = allocations(|| {
        for _ in 0..200 {
            playing.mixer.mix(&mut mix, 0.0, playing.time.now());
        }
    });
    assert_eq!(seen, 0, "the mixer allocated or freed");
    assert!(playing.from().unwrap() > 3.0);
}

/// Paused, the output plays all it was given. What is heard after that is no
/// longer from the pause in the sound that it was in.
#[test]
fn paused_in_a_pause_its_clock_goes_on_from_where_it_was() {
    let mut playing = Playing::of(&PAUSE, 0.5);
    playing.source.set_effects(SKIPS);
    while playing.from().unwrap() < 2.5 {
        playing.mix();
    }
    let rate = playing.source.clock.pace();
    playing.source.set_playing(false);
    playing.mix();
    playing.source.set_playing(true);
    playing.mix();
    let mixed = playing.mixed.last().unwrap();
    let ago = mixed.from - mixed.clock.0;
    assert_eq!((rate, mixed.clock.1), (1.0, 1.0));
    assert!((ago - 0.5).abs() < 0.1, "{ago} s before");
}

/// After a seek, what is heard before the new sound is none of it: the clock
/// starts as long before it as the output takes, at its own speed.
#[test]
fn after_a_seek_in_a_pause_its_clock_starts_at_its_own_speed() {
    let mut playing = Playing::of(&PAUSE, 0.5);
    playing.source.set_effects(SKIPS);
    while playing.from().unwrap() < 2.8 {
        playing.mix();
    }
    let source = &playing.source;
    source.serial.store(1, Ordering::Release);
    source.clear(1);
    source.clock.set(9.5);
    source.push(ramp(48_000, 10.0, 48_000));
    playing.mix();
    let mixed = playing.mixed.last().unwrap();
    assert_eq!((mixed.from, mixed.clock.1), (10.0, 1.0));
    assert!((mixed.clock.0 - 9.5).abs() < 1e-6, "{}", mixed.clock.0);
}

/// An output that plays the sound later hears another speed later too.
#[test]
fn a_change_of_speed_reaches_the_clock_when_it_is_heard() {
    let mut playing = Playing::of(&[(4.0, true)], 1.0);
    for _ in 0..150 {
        playing.mix();
    }
    playing.source.speed.store(2.0);
    for _ in 0..110 {
        playing.mix();
    }
    let clock = |mix: usize| playing.mixed[mix].clock;
    // What was given a second before is heard now.
    for mix in 100..260 {
        let off = clock(mix).0 - playing.mixed[mix - 100].from;
        assert!(off.abs() < 0.03, "{off} s off at mix {mix}");
    }
    assert_eq!((clock(240).1, clock(259).1), (1.0, 2.0));
}

/// The clock runs in a mix as fast as the sound at its start is heard, also
/// where the pause ends in the middle of it.
#[test]
fn the_clock_runs_as_fast_as_the_start_of_a_mix() {
    for frames in [512, 700, 1024] {
        let mut playing = Playing::of(&PAUSE, 0.0);
        playing.frames = frames;
        playing.source.set_effects(SKIPS);
        playing.mix_on();
        let mut ends = 0;
        for [mix, next] in playing.mixed.array_windows() {
            // How many times as long as the mix the sound in it is.
            let long = (next.from - mix.from) * 48_000.0 / frames as f64;
            if long < 1.001 {
                assert_eq!(mix.clock.1, 1.0, "at {}", mix.from);
            } else if long > 2.0 {
                assert_eq!(mix.clock.1, 4.0, "at {}", mix.from);
                ends += usize::from(long < 3.999);
            }
        }
        assert_eq!(ends, 1, "in mixes of {frames} frames");
    }
}

/// The sound over in a pause, the picture goes on at its own speed.
#[test]
fn sound_that_ends_in_a_pause_leaves_the_clock_at_its_own_speed() {
    let mut playing = Playing::of(&PAUSE[..2], 0.3);
    playing.source.set_effects(SKIPS);
    playing.mix_on();
    assert_eq!(playing.source.clock.pace(), 4.0, "still heard");
    playing.mix();
    assert_eq!(playing.source.clock.pace(), 1.0);
}

/// Back from a cast device, nothing of the pause is heard any more.
#[test]
fn back_from_a_cast_in_a_pause_its_clock_runs_at_its_own_speed() {
    let mut playing = Playing::of(&PAUSE, 0.5);
    playing.source.set_effects(SKIPS);
    while playing.from().unwrap() < 2.85 {
        playing.mix();
    }
    playing.source.set_elsewhere(true);
    playing.mix();
    playing.source.set_elsewhere(false);
    playing.mix();
    let mixed = playing.mixed.last().unwrap();
    let ago = mixed.from - mixed.clock.0;
    assert_eq!(mixed.clock.1, 1.0);
    assert!((ago - 0.5).abs() < 0.1, "{ago} s before");
}

/// Heard on a cast device, which plays the pause as it is, the clock runs as
/// that does.
#[test]
fn cast_in_a_pause_its_clock_runs_at_its_own_speed() {
    let mut playing = Playing::of(&PAUSE, 0.0);
    playing.source.set_effects(SKIPS);
    while playing.from().unwrap() < 2.0 {
        playing.mix();
    }
    assert_eq!(playing.source.clock.pace(), 4.0);
    playing.source.set_elsewhere(true);
    playing.mix();
    assert_eq!(playing.source.clock.pace(), 1.0);
}
