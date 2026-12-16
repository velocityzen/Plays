//! A pool of hardware video decoders.
//!
//! A decoder on the GPU costs more to start than to keep: VideoToolbox
//! makes its session at the first frame, and closing one blocks for 3 to
//! 13 ms, with the next session made meanwhile waiting on it. The pool
//! keeps decoders let go of, flushed, for the next task that decodes a
//! stream of the same parameters, and closes the rest on a thread of its
//! own. Where the hardware keeps the pictures a decoder refers to past a
//! flush (`KEEPS_REFERENCES`), one taken from the pool counts as flushed
//! by a seek: it's opened anew where decoding starts from a keyframe that
//! doesn't start afresh (`keyframe::Keyframes::starts_afresh`).
//!
//! It also says when background decoding (prefetching, previews) may
//! decode a packet: the hardware decodes about as many pixels a second in
//! all whatever the number of decoders, so the background slows
//! playback once playback takes much of it.
//!
//! What it does is set by a `Policy`, which may change as it goes.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{LazyLock, Mutex as StdMutex};
use std::thread;
use std::time::{Duration, Instant};

use ffmpeg::codec;
use ffmpeg_next as ffmpeg;
use parking_lot::{Condvar, Mutex};

use crate::Hardware;

/// Pixels a second the hardware decodes in all, as measured on an M4 Max:
/// about 730 frames of 4K. A pool for real would learn it from what its
/// decoders decode.
const CAPACITY: f64 = 6.0e9;
/// How long a playing decoder counts as playing after its last packet.
const PLAYING_FOR: Duration = Duration::from_millis(250);

/// When background decoding may decode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Admission {
    /// Whenever it likes.
    Free,
    /// No more than this many packets decode at once in the background,
    /// one at least.
    Cap(usize),
    /// As many as playback leaves room for: 4 while it takes less than a
    /// sixth of the hardware, 2 below a third, else 1.
    Adaptive,
}

/// What the pool does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Policy {
    /// Decoders let go of are kept for the next task.
    pub reuse: bool,
    /// How many are kept at most, the oldest closed past them.
    pub idle_max: usize,
    /// How long one is kept unused.
    pub idle_ttl: Duration,
    /// Decoders are closed on a thread of their own, not the one letting
    /// go of them.
    pub close_apart: bool,
    pub admission: Admission,
}

impl Policy {
    /// None kept: every decoder opened for its task, and closed by the
    /// thread letting go of it.
    pub const NONE: Self = Self {
        reuse: false,
        idle_max: 0,
        idle_ttl: Duration::ZERO,
        close_apart: false,
        admission: Admission::Free,
    };
    /// Decoders closed apart, nothing else.
    pub const CLOSE_APART: Self = Self {
        close_apart: true,
        ..Self::NONE
    };
    /// Kept for reuse, four at most, for ten seconds, closed apart.
    pub const POOLED: Self = Self {
        reuse: true,
        idle_max: 4,
        idle_ttl: Duration::from_secs(10),
        close_apart: true,
        admission: Admission::Free,
    };
}

/// What tells decoders of one stream from another's: what VideoToolbox
/// makes its session of, what FFmpeg puts on each frame from the stream's
/// parameters where the stream doesn't say (its colors, and its side data,
/// as a rotation or HDR's mastering), and the threads decoding.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    id: u32,
    width: i32,
    height: i32,
    format: i32,
    tag: u32,
    extradata: Vec<u8>,
    /// Range, primaries, transfer and matrix.
    colors: [u32; 4],
    /// Each kind of side data, and what it holds.
    side_data: Vec<(u32, Vec<u8>)>,
    threads: usize,
}

impl Key {
    /// Of a decoder for the stream of `parameters`, on `threads` threads.
    pub fn new(parameters: &codec::Parameters, threads: usize) -> Self {
        let tags = ffmpeg_safe::Tags::of_parameters(parameters);
        // SAFETY: reading fields of valid parameters; the extradata is as
        // long as it says.
        unsafe {
            let p = parameters.as_ptr();
            let extradata = if (*p).extradata.is_null() || (*p).extradata_size <= 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts((*p).extradata, (*p).extradata_size as usize).to_vec()
            };
            let count = usize::try_from((*p).nb_coded_side_data).unwrap_or(0);
            let side_data = if (*p).coded_side_data.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts((*p).coded_side_data, count)
                    .iter()
                    .map(|side| {
                        let data = if side.data.is_null() {
                            Vec::new()
                        } else {
                            std::slice::from_raw_parts(side.data, side.size).to_vec()
                        };
                        (side.type_ as u32, data)
                    })
                    .collect()
            };
            Self {
                id: (*p).codec_id as u32,
                width: (*p).width,
                height: (*p).height,
                format: (*p).format,
                tag: (*p).codec_tag,
                extradata,
                colors: [tags.range, tags.primaries, tags.transfer, tags.space],
                side_data,
                threads,
            }
        }
    }
}

/// What a pool has done since its counts were last reset.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    /// Decoders opened on the GPU anew.
    pub opened: u64,
    /// Decoders taken from those kept.
    pub reused: u64,
    /// Decoders on the GPU closed.
    pub closed: u64,
    /// Decoders closed by the thread letting go of them, and how long it
    /// waited for them in all.
    pub close_waits: u64,
    pub close_waited: Duration,
    /// Decoders closed for being kept too long, or past how many are.
    pub expired: u64,
    /// The most decoders on the GPU at once, at work and kept.
    pub peak_open: usize,
    /// The most kept at once.
    pub peak_idle: usize,
    /// Background packets that waited to be decoded, and how long in all.
    pub admission_waits: u64,
    pub admission_waited: Duration,
}

struct Idle {
    key: Key,
    decoder: ffmpeg::decoder::Video,
    hardware: Hardware,
    since: Instant,
}

struct State {
    policy: Policy,
    idle: Vec<Idle>,
    /// Decoders on the GPU at work.
    active: usize,
    stats: Stats,
    /// Playing decoders, each with the pixels a second it decodes and
    /// when it last decoded.
    playing: Vec<(u64, f64, Instant)>,
    /// Background packets decoding now.
    background: usize,
    /// Background packets waiting for room now.
    waiting: usize,
}

impl State {
    fn note_open(&mut self) {
        let open = self.active + self.idle.len();
        self.stats.peak_open = self.stats.peak_open.max(open);
        self.stats.peak_idle = self.stats.peak_idle.max(self.idle.len());
    }
}

/// What the closing thread is sent.
enum Job {
    Close(ffmpeg::decoder::Video),
    /// Say when what was sent before is closed.
    Mark(Sender<()>),
    /// Look again at when those kept are due: one was kept, or the time
    /// they're kept for changed.
    Look,
}

/// Decoders kept, and what's decoding. It's taken as `'static`, as its
/// decoders give themselves back to it: kept in a static, or leaked.
pub struct Pool {
    state: Mutex<State>,
    admitted: Condvar,
    closing: StdMutex<Option<Sender<Job>>>,
    /// Rung as a background packet starts waiting, for tests to wait on.
    #[cfg(test)]
    waits: Condvar,
}

/// A pool that keeps none, each decoder closed where it's let go of: for
/// decoding that shares none.
pub fn keeping_none() -> &'static Pool {
    static NONE: LazyLock<Pool> = LazyLock::new(|| Pool::new(Policy::NONE));
    &NONE
}

/// Tells one decoding task from the others, as `Pool::playing` has them,
/// whichever pool they decode with.
pub fn new_id() -> u64 {
    static IDS: AtomicU64 = AtomicU64::new(1);
    IDS.fetch_add(1, Ordering::Relaxed)
}

impl fmt::Debug for Pool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pool")
            .field("policy", &self.policy())
            .finish_non_exhaustive()
    }
}

impl Pool {
    pub fn new(policy: Policy) -> Self {
        Self {
            state: Mutex::new(State {
                policy,
                idle: Vec::new(),
                active: 0,
                stats: Stats::default(),
                playing: Vec::new(),
                background: 0,
                waiting: 0,
            }),
            admitted: Condvar::new(),
            closing: StdMutex::new(None),
            #[cfg(test)]
            waits: Condvar::new(),
        }
    }

    /// Do as `policy` says from now on; decoders kept past what it keeps
    /// are closed.
    pub fn set_policy(&'static self, policy: Policy) {
        let closed: Vec<_> = {
            let mut state = self.state.lock();
            state.policy = policy;
            let keep = if policy.reuse { policy.idle_max } else { 0 };
            let over = state.idle.len().saturating_sub(keep);
            state.stats.expired += over as u64;
            state.idle.drain(..over).collect()
        };
        for idle in closed {
            self.close(idle.decoder, policy.close_apart, true);
        }
        if !self.state.lock().idle.is_empty() {
            self.look();
        }
        self.admitted.notify_all();
    }

    pub fn policy(&self) -> Policy {
        self.state.lock().policy
    }

    pub fn stats(&self) -> Stats {
        self.state.lock().stats
    }

    /// Start counting afresh, the peaks from what's open now.
    pub fn reset_stats(&self) {
        let mut state = self.state.lock();
        state.stats = Stats::default();
        state.note_open();
    }

    /// How many decoders on the GPU are at work, and how many kept.
    pub fn counts(&self) -> (usize, usize) {
        let state = self.state.lock();
        (state.active, state.idle.len())
    }

    /// How many background packets wait for room now.
    pub fn waiting(&self) -> usize {
        self.state.lock().waiting
    }

    /// How many background packets decode now.
    pub fn background(&self) -> usize {
        self.state.lock().background
    }

    /// Close every decoder kept, and wait for those closing apart.
    pub fn drain(&'static self) {
        let idle = std::mem::take(&mut self.state.lock().idle);
        for idle in idle {
            self.close(idle.decoder, false, true);
        }
        let (done, wait) = mpsc::channel();
        if let Some(sender) = self.closer()
            && sender.send(Job::Mark(done)).is_ok()
        {
            let _ = wait.recv();
        }
    }

    /// Hold `decoder`, opened anew, on the GPU as `hardware` says, as a
    /// decoder of `key`'s.
    pub fn opened(
        &'static self,
        decoder: ffmpeg::decoder::Video,
        key: Key,
        hardware: Option<Hardware>,
    ) -> Pooled {
        if hardware.is_some() {
            let mut state = self.state.lock();
            state.stats.opened += 1;
            state.active += 1;
            state.note_open();
        }
        Pooled {
            pool: self,
            decoder: Some(decoder),
            key: hardware.map(|_| key),
            hardware,
            reused: false,
            spoiled: false,
        }
    }

    /// One kept for a stream of `key`'s, where the policy reuses them.
    pub fn take(&'static self, key: &Key) -> Option<Pooled> {
        let mut state = self.state.lock();
        if !state.policy.reuse {
            return None;
        }
        let at = state.idle.iter().rposition(|idle| idle.key == *key)?;
        let idle = state.idle.remove(at);
        state.stats.reused += 1;
        state.active += 1;
        Some(Pooled {
            pool: self,
            decoder: Some(idle.decoder),
            key: Some(idle.key),
            hardware: Some(idle.hardware),
            reused: true,
            spoiled: false,
        })
    }

    /// Take back a decoder let go of: kept, or closed.
    fn give_back(
        &'static self,
        decoder: ffmpeg::decoder::Video,
        kept: Option<(Key, Hardware)>,
        spoiled: bool,
    ) {
        self.give_back_resting(decoder, kept, spoiled, rest);
    }

    /// As `give_back`, one to be kept readied by `rest`, the pool's lock
    /// let go of: a flush on VideoToolbox waits for the frames in flight,
    /// and every decoder decoding takes the lock for each.
    fn give_back_resting(
        &'static self,
        mut decoder: ffmpeg::decoder::Video,
        kept: Option<(Key, Hardware)>,
        spoiled: bool,
        rest: impl FnOnce(&mut ffmpeg::decoder::Video),
    ) {
        let Some((key, hardware)) = kept else {
            // In software: its threads end as it closes.
            let apart = self.state.lock().policy.close_apart;
            self.close(decoder, apart, false);
            return;
        };
        let policy = {
            let mut state = self.state.lock();
            state.active = state.active.saturating_sub(1);
            state.policy
        };
        if !keeps(policy) || spoiled {
            self.close(decoder, policy.close_apart, true);
            return;
        }
        rest(&mut decoder);
        let mut state = self.state.lock();
        // As it's now, were it set while it rested.
        let policy = state.policy;
        if !keeps(policy) {
            drop(state);
            self.close(decoder, policy.close_apart, true);
            return;
        }
        state.idle.push(Idle {
            key,
            decoder,
            hardware,
            since: Instant::now(),
        });
        let over = state.idle.len().saturating_sub(policy.idle_max);
        let closed: Vec<_> = state.idle.drain(..over).collect();
        state.stats.expired += closed.len() as u64;
        state.note_open();
        drop(state);
        for idle in closed {
            self.close(idle.decoder, policy.close_apart, true);
        }
        // The closing thread lets go of those kept too long.
        self.look();
    }

    /// Have the closing thread look again at when those kept are due.
    fn look(&'static self) {
        if let Some(sender) = self.closer() {
            let _ = sender.send(Job::Look);
        }
    }

    /// Close `decoder`: on the closing thread if `apart`, else here, timed.
    /// `counted` where it's on the GPU.
    fn close(&'static self, decoder: ffmpeg::decoder::Video, apart: bool, counted: bool) {
        if counted {
            self.state.lock().stats.closed += 1;
        }
        if apart && let Some(sender) = self.closer() {
            if let Err(mpsc::SendError(Job::Close(decoder))) = sender.send(Job::Close(decoder)) {
                drop(decoder);
            }
            return;
        }
        let started = Instant::now();
        drop(decoder);
        if counted {
            let mut state = self.state.lock();
            state.stats.close_waits += 1;
            state.stats.close_waited += started.elapsed();
        }
    }

    /// The closing thread's way in, started for the first.
    fn closer(&'static self) -> Option<Sender<Job>> {
        let mut closing = self.closing.lock().unwrap_or_else(|e| e.into_inner());
        if closing.is_none() {
            let (sender, receiver) = mpsc::channel();
            let spawned = thread::Builder::new()
                .name("decoder pool".into())
                .spawn(move || self.run_closer(receiver));
            if spawned.is_ok() {
                *closing = Some(sender);
            }
        }
        closing.clone()
    }

    /// Close what's sent, and those kept past their time: waiting for
    /// what's sent while none is kept, else till the first is due.
    fn run_closer(&'static self, receiver: Receiver<Job>) {
        loop {
            let job = match self.due_in(Instant::now()) {
                None => receiver
                    .recv()
                    .map_err(|mpsc::RecvError| RecvTimeoutError::Disconnected),
                Some(wait) => receiver.recv_timeout(wait),
            };
            match job {
                Ok(Job::Close(decoder)) => drop(decoder),
                Ok(Job::Mark(done)) => {
                    let _ = done.send(());
                }
                Ok(Job::Look) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.expire(Instant::now());
        }
    }

    /// How long from `now` till the first decoder kept is past its time:
    /// none while none is kept.
    fn due_in(&self, now: Instant) -> Option<Duration> {
        let state = self.state.lock();
        due_in(
            state.policy.idle_ttl,
            state.idle.iter().map(|idle| idle.since),
            now,
        )
    }

    /// Close, here, those kept past their time at `now`.
    fn expire(&self, now: Instant) {
        let expired: Vec<_> = {
            let mut state = self.state.lock();
            let ttl = state.policy.idle_ttl;
            let (old, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut state.idle)
                .into_iter()
                .partition(|idle| now.saturating_duration_since(idle.since) >= ttl);
            state.idle = kept;
            state.stats.expired += old.len() as u64;
            state.stats.closed += old.len() as u64;
            old
        };
        drop(expired);
    }

    /// Note that the playing decoder `id` (`new_id`) decodes `pixels` a
    /// second: playback the background makes room for.
    pub fn playing(&self, id: u64, pixels: f64) {
        self.playing_at(id, pixels, Instant::now());
    }

    /// Note that the playing decoder `id` decodes `pixels` a second, its
    /// last packet decoded at `now`.
    fn playing_at(&self, id: u64, pixels: f64, now: Instant) {
        let mut state = self.state.lock();
        forget_quiet(&mut state, now);
        match state.playing.iter_mut().find(|(at, _, _)| *at == id) {
            Some(entry) => {
                entry.1 = pixels;
                entry.2 = now;
            }
            None => state.playing.push((id, pixels, now)),
        }
    }

    /// The share of the hardware playback takes at `now`, those that
    /// stopped a while before it let go of.
    pub fn playing_share(&self, now: Instant) -> f64 {
        share(&mut self.state.lock(), now)
    }

    /// Wait till a background packet may decode, as the policy says.
    pub fn admit(&'static self) -> Permit {
        let mut state = self.state.lock();
        let started = Instant::now();
        let mut waited = false;
        loop {
            if let Some(permit) = self.admitted(&mut state, Instant::now()) {
                if waited {
                    state.waiting -= 1;
                    state.stats.admission_waits += 1;
                    state.stats.admission_waited += started.elapsed();
                }
                return permit;
            }
            if !waited {
                waited = true;
                state.waiting += 1;
                #[cfg(test)]
                self.waits.notify_all();
            }
            match state.policy.admission {
                // Playback stops counting a while after its last packet,
                // which makes room unasked.
                Admission::Adaptive => {
                    self.admitted.wait_for(&mut state, PLAYING_FOR);
                }
                // Room's made only as a packet's done or the policy
                // changes, each of which says so.
                Admission::Free | Admission::Cap(_) => self.admitted.wait(&mut state),
            }
        }
    }

    /// Room for a background packet at `now`, where the policy leaves it
    /// any.
    fn admitted(&'static self, state: &mut State, now: Instant) -> Option<Permit> {
        let most = match state.policy.admission {
            Admission::Free => usize::MAX,
            Admission::Cap(most) => most.max(1),
            Admission::Adaptive => {
                let share = share(state, now);
                if share < 1.0 / 6.0 {
                    4
                } else if share < 1.0 / 3.0 {
                    2
                } else {
                    1
                }
            }
        };
        (state.background < most).then(|| {
            state.background += 1;
            Permit { pool: self }
        })
    }
}

/// Let go of the decoders playing that stopped a while before `now`.
fn forget_quiet(state: &mut State, now: Instant) {
    state
        .playing
        .retain(|&(_, _, at)| now.saturating_duration_since(at) < PLAYING_FOR);
}

/// The share of the hardware the decoders playing at `now` take, those
/// that stopped a while before let go of.
fn share(state: &mut State, now: Instant) -> f64 {
    forget_quiet(state, now);
    state
        .playing
        .iter()
        .map(|(_, pixels, _)| pixels)
        .sum::<f64>()
        / CAPACITY
}

/// A decoder of a pool's: given back to it once let go of.
pub struct Pooled {
    pool: &'static Pool,
    decoder: Option<ffmpeg::decoder::Video>,
    /// Its key, where it decodes on the GPU and may be kept.
    key: Option<Key>,
    hardware: Option<Hardware>,
    /// Whether it was taken from those kept.
    reused: bool,
    /// Whether it failed to decode something: closed, never kept.
    spoiled: bool,
}

impl Pooled {
    pub fn hardware(&self) -> Option<Hardware> {
        self.hardware
    }

    /// Whether it was taken from those kept: it holds pictures of the
    /// stream decoded before, as one flushed by a seek does.
    pub fn reused(&self) -> bool {
        self.reused
    }

    /// Note that it failed to decode something: it isn't kept for another
    /// task, which would start with whatever state that left it in.
    pub fn spoil(&mut self) {
        self.spoiled = true;
    }
}

impl std::ops::Deref for Pooled {
    type Target = ffmpeg::decoder::Video;

    fn deref(&self) -> &Self::Target {
        self.decoder.as_ref().expect("held till dropped")
    }
}

impl std::ops::DerefMut for Pooled {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.decoder.as_mut().expect("held till dropped")
    }
}

impl Drop for Pooled {
    fn drop(&mut self) {
        if let Some(decoder) = self.decoder.take() {
            let kept = self.key.take().zip(self.hardware);
            self.pool.give_back(decoder, kept, self.spoiled);
        }
    }
}

/// Room for a background packet to decode, while held: counted whatever
/// the admission, so that one capped later counts those decoding.
pub struct Permit {
    pool: &'static Pool,
}

impl Drop for Permit {
    fn drop(&mut self) {
        self.pool.state.lock().background -= 1;
        self.pool.admitted.notify_one();
    }
}

/// Whether `policy` keeps decoders let go of.
fn keeps(policy: Policy) -> bool {
    policy.reuse && policy.idle_max > 0
}

/// Ready `decoder` to be kept: flushed, and passing over no frame,
/// whatever it was told to pass over.
fn rest(decoder: &mut ffmpeg::decoder::Video) {
    decoder.flush();
    decoder.skip_frame(ffmpeg::Discard::Default);
}

/// How long from `now` till the first of those kept since `kept` is
/// past `ttl`: none where none is kept, or none ever will be, so long is
/// `ttl`; no time where one is past it.
fn due_in(
    ttl: Duration,
    kept: impl IntoIterator<Item = Instant>,
    now: Instant,
) -> Option<Duration> {
    kept.into_iter()
        .filter_map(|since| since.checked_add(ttl))
        .map(|due| due.saturating_duration_since(now))
        .min()
}

#[cfg(test)]
#[path = "tests/pool.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/pool_properties.rs"]
mod properties;
