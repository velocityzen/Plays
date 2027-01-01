//! What an audio source and a mixer tell a test, and what a test asks of
//! them: each change to what a source has queued, how long a mixer reaches
//! for a lock, and whether an output with nothing to hear it sleeps.

use super::*;

/// A test's hooks into an audio source.
#[derive(Default)]
pub struct SourceHooked {
    /// Woken each time what's queued changes, for a test that waits for
    /// sound.
    queue_changed: Condvar,
}

impl SourceHooks for SourceHooked {
    fn published(&self) {
        self.queue_changed.notify_all();
    }
}

/// A test's hooks into a mixer.
pub struct MixerHooked {
    /// How long it tries for a lock another thread has before going on
    /// without it: `LOCK_REACH`, or for one that mustn't miss sound for a
    /// thread the system put to sleep, as long as it takes.
    reach: Option<Duration>,
    /// Whether an output with nothing to hear it sleeps, as nothing plays.
    asleep: AtomicBool,
    /// How many times it fell asleep, rung or not.
    naps: AtomicU64,
    /// Whether a test mixes it as it moves its time on (`mix_driven`),
    /// nothing else mixing it.
    driven: AtomicBool,
}

impl Default for MixerHooked {
    fn default() -> Self {
        Self {
            reach: Some(LOCK_REACH),
            asleep: AtomicBool::new(false),
            naps: AtomicU64::new(0),
            driven: AtomicBool::new(false),
        }
    }
}

impl MixerHooks for MixerHooked {
    /// While the test drives it, as long as it takes. A step's sound is
    /// mixed in an instant, so a thread the system puts to sleep with a
    /// lock would take the whole step from it, where a device misses a
    /// period.
    fn reach(&self) -> Option<Duration> {
        if self.driven.load(Ordering::Relaxed) {
            return None;
        }
        self.reach
    }

    fn sleeping(&self, asleep: bool) {
        self.asleep.store(asleep, Ordering::Relaxed);
        if asleep {
            self.naps.fetch_add(1, Ordering::Relaxed);
        }
        crate::testing::changed();
    }

    /// On a test's time, the test mixes it as it moves its time on.
    fn driving(&self, time: &Time) -> bool {
        let driven = matches!(time, Time::Executor(_) | Time::Stepped(_));
        if driven {
            self.driven.store(true, Ordering::Relaxed);
        }
        driven
    }

    fn let_go(&self) {
        self.driven.store(false, Ordering::Relaxed);
    }
}

impl AudioSource {
    /// What `see` makes of the chunks queued, as the mixer adds them in.
    #[cfg(test)]
    pub(crate) fn chunks<T>(&self, see: impl FnOnce(&VecDeque<AudioChunk>) -> T) -> T {
        see(&self.queue.lock().chunks)
    }

    /// What `read` gives, read while another thread holds the queue's lock,
    /// which the mixer waits on: it mustn't wait on it.
    #[cfg(test)]
    pub(crate) fn read_while_held<T>(&self, read: impl FnOnce() -> T) -> T {
        crate::tests::read_while_held(&self.queue, read)
    }

    /// Until `seconds` of sound are queued for the seek its player wants
    /// to hear, or all there is: for a test, which mixes no sooner.
    pub fn wait_queued(&self, seconds: f64) {
        let mut queue = self.queue.lock();
        while !self.has_queued(&queue, seconds) {
            self.hooks.queue_changed.wait(&mut queue);
        }
    }

    /// The clock of the player.
    pub fn clock(&self) -> &Clock {
        &self.clock
    }

    /// The serial of the latest seek of the player.
    pub fn serial(&self) -> u64 {
        self.serial.load(Ordering::Acquire)
    }

    /// Whether the sound plays on another device.
    pub fn is_elsewhere(&self) -> bool {
        self.elsewhere.load(Ordering::Relaxed)
    }

    /// Until less than `seconds` of sound is queued, as it's heard.
    pub fn wait_queued_below(&self, seconds: f64) {
        let mut queue = self.queue.lock();
        while queue.buffered_seconds() >= seconds {
            self.hooks.queue_changed.wait(&mut queue);
        }
    }

    /// Whether `queue`, its own, holds `seconds` of sound for the seek its
    /// player wants to hear, or all there is.
    pub(super) fn has_queued(&self, queue: &AudioQueue, seconds: f64) -> bool {
        queue.serial == self.serial.load(Ordering::Acquire)
            && (queue.buffered_seconds() >= seconds || queue.coming != Coming::More)
    }
}

impl Mixer {
    /// A mixer with no audio device behind it: tests pull samples with
    /// [`Mixer::mix`].
    pub fn detached(sample_rate: u32) -> Arc<Self> {
        Self::new(sample_rate)
    }

    /// As `detached`, but it waits for each lock as long as another thread
    /// has it: for tests that mix as fast as sound is queued.
    pub fn patient(sample_rate: u32) -> Arc<Self> {
        let hooks = MixerHooked {
            reach: None,
            ..MixerHooked::default()
        };
        Arc::new(Self {
            hooks,
            ..Arc::into_inner(Self::detached(sample_rate)).unwrap()
        })
    }

    /// How many times an output with nothing to hear it fell asleep.
    pub fn naps(&self) -> u64 {
        self.hooks.naps.load(Ordering::Relaxed)
    }

    /// Whether an output with nothing to hear it sleeps, as nothing plays.
    pub fn asleep(&self) -> bool {
        self.hooks.asleep.load(Ordering::Relaxed)
    }

    /// Say whether a test mixes it from now on, nothing else mixing it.
    pub fn set_driven(&self, driven: bool) {
        self.hooks.driven.store(driven, Ordering::Relaxed);
    }

    /// Mix what plays in the `by` its time just moved on by, `PERIOD` at
    /// a time, each mixed as it was heard, as an output playing nowhere
    /// does: if a test mixes it (`set_driven`).
    pub fn mix_driven(&self, by: Duration) {
        /// How much is mixed at once.
        const PERIOD: Duration = Duration::from_millis(10);
        if !self.hooks.driven.load(Ordering::Relaxed) {
            return;
        }
        let rate = f64::from(self.sample_rate());
        let start = self.time.now() - by;
        let mut mix = Vec::new();
        let mut mixed = Duration::ZERO;
        while mixed < by {
            let period = PERIOD.min(by - mixed);
            let frames = (period.as_secs_f64() * rate).round() as usize;
            mix.resize(frames * SOURCE_CHANNELS, 0.0);
            self.mix(&mut mix, 0.0, start + mixed);
            mixed += period;
        }
    }
}
