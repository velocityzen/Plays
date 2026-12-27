//! Keeps hardware decoders for later use, and limits decoding in the
//! background.
//!
//! It takes time to start and to close a decoder on the GPU. The pool keeps a
//! decoder that is no longer used, and gives it to the next task with a stream
//! of the same parameters. It closes the other decoders on its own thread,
//! because closing one with VideoToolbox blocks for 3 to 13 ms.
//!
//! If [`KEEPS_REFERENCES`](crate::KEEPS_REFERENCES) is `true`, a decoder from
//! the pool can still have pictures of its earlier stream. Treat it like a
//! decoder after a seek: open it again if the first keyframe does not [start
//! afresh](crate::keyframe::Keyframes::starts_afresh).
//!
//! The hardware can decode only a certain number of pixels per second, for all
//! decoders together. Too much decoding in the background, for example for
//! previews, slows playback down. A background task therefore asks for a
//! [`Permit`] before each packet, with [`Pool::admit`].
//!
//! A [`Policy`] sets what the pool does. It can change at any time.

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

/// The limit for decoding in the background.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Admission {
    /// There is no limit.
    Free,
    /// The maximum number of packets that are decoded at the same time. The
    /// minimum is 1.
    Cap(usize),
    /// The limit depends on the share of the hardware that playback uses.
    ///
    /// At most 4 packets are decoded at the same time if the share is less
    /// than 1/6. The limit is 2 if it is less than 1/3, and 1 otherwise.
    Adaptive,
}

/// The settings of a [`Pool`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Policy {
    /// Whether to keep decoders for the next task.
    pub reuse: bool,
    /// The maximum number of decoders to keep. The pool closes the oldest ones
    /// first.
    pub idle_max: usize,
    /// The maximum time to keep a decoder that nobody uses.
    pub idle_ttl: Duration,
    /// Whether to close decoders on a separate thread. If it is `false`, the
    /// thread that drops a decoder also closes it.
    pub close_apart: bool,
    /// The limit for decoding in the background.
    pub admission: Admission,
}

impl Policy {
    /// Keeps no decoders. The thread that drops a decoder also closes it.
    pub const NONE: Self = Self {
        reuse: false,
        idle_max: 0,
        idle_ttl: Duration::ZERO,
        close_apart: false,
        admission: Admission::Free,
    };
    /// Keeps no decoders, but closes them on a separate thread.
    pub const CLOSE_APART: Self = Self {
        close_apart: true,
        ..Self::NONE
    };
    /// Keeps up to four decoders for ten seconds, and closes them on a
    /// separate thread.
    pub const POOLED: Self = Self {
        reuse: true,
        idle_max: 4,
        idle_ttl: Duration::from_secs(10),
        close_apart: true,
        admission: Admission::Free,
    };
}

/// Identifies the stream that a decoder was opened for.
///
/// Two streams with the same key can use the same decoder. The key contains
/// the codec, the size, the pixel format, the extradata, the colors, the side
/// data and the number of threads.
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
    /// Creates the key of a decoder for the stream with `parameters`, on
    /// `threads` threads.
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

/// The activity of a pool since the last call of [`Pool::reset_stats`]. All
/// decoders here are on the GPU.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    /// The number of new decoders.
    pub opened: u64,
    /// The number of times that a kept decoder was used again.
    pub reused: u64,
    /// The number of closed decoders.
    pub closed: u64,
    /// The number of decoders that were not closed on the separate thread, so
    /// that their caller waited.
    pub close_waits: u64,
    /// The total time of these waits.
    pub close_waited: Duration,
    /// The number of kept decoders that were closed because of
    /// [`Policy::idle_ttl`] or [`Policy::idle_max`].
    pub expired: u64,
    /// The highest number of open decoders at one time, both used and kept.
    pub peak_open: usize,
    /// The highest number of kept decoders at one time.
    pub peak_idle: usize,
    /// The number of background packets that waited for a [`Permit`].
    pub admission_waits: u64,
    /// The total time of these waits.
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

/// Keeps decoders, and counts the ones that decode now.
///
/// Most methods need a `'static` reference, because each decoder keeps a
/// reference to its pool. Store the pool in a `static`, or leak it.
pub struct Pool {
    state: Mutex<State>,
    admitted: Condvar,
    closing: StdMutex<Option<Sender<Job>>>,
    /// Rung as a background packet starts waiting, for tests to wait on.
    #[cfg(test)]
    waits: Condvar,
}

/// Returns a shared pool that keeps no decoders. Use it if you do not need a
/// pool.
pub fn keeping_none() -> &'static Pool {
    static NONE: LazyLock<Pool> = LazyLock::new(|| Pool::new(Policy::NONE));
    &NONE
}

/// Returns a new id for [`Pool::report_playing`]. Each id is unique in the
/// process.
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
    /// Creates an empty pool.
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

    /// Changes the policy. The pool closes kept decoders that the new policy
    /// does not allow.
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

    /// Returns the current policy.
    pub fn policy(&self) -> Policy {
        self.state.lock().policy
    }

    /// Returns the activity of the pool.
    pub fn stats(&self) -> Stats {
        self.state.lock().stats
    }

    /// Sets all counts to 0. The two highest numbers start again with the
    /// decoders that are open now.
    pub fn reset_stats(&self) {
        let mut state = self.state.lock();
        state.stats = Stats::default();
        state.note_open();
    }

    /// Returns the number of decoders on the GPU that are used, and the number
    /// that are kept.
    pub fn counts(&self) -> (usize, usize) {
        let state = self.state.lock();
        (state.active, state.idle.len())
    }

    /// Returns the number of background packets that wait for a permit.
    pub fn waiting(&self) -> usize {
        self.state.lock().waiting
    }

    /// Returns the number of background packets that have a permit.
    pub fn background(&self) -> usize {
        self.state.lock().background
    }

    /// Closes all kept decoders, and waits until the separate thread has
    /// closed its decoders too.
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

    /// Adds a new decoder to the pool, and returns it in a [`Pooled`].
    ///
    /// `hardware` is the hardware that it uses. The pool keeps the decoder
    /// later only if this is not `None`. `key` identifies its stream.
    pub fn register(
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

    /// Takes the newest kept decoder with this key.
    ///
    /// Returns `None` if there is none, or if the policy does not allow reuse.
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

    /// Reports that a decoder is used for playback and decodes `pixels` pixels
    /// per second.
    ///
    /// `id` comes from [`new_id`] and identifies the decoder. Repeat the call
    /// while the video plays, because the pool forgets the decoder after 250
    /// ms.
    pub fn report_playing(&self, id: u64, pixels: f64) {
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

    /// Returns the share of the hardware that playback uses at the time `now`.
    /// The value 1.0 means the full estimated capacity.
    pub fn playing_share(&self, now: Instant) -> f64 {
        share(&mut self.state.lock(), now)
    }

    /// Waits until the policy allows the background to decode a packet. Keep
    /// the permit until the packet is decoded.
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

/// A decoder that belongs to a [`Pool`].
///
/// When this value is dropped, the decoder returns to the pool, which keeps or
/// closes it.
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
    /// Returns the hardware that the decoder uses, or `None` if it works in
    /// software.
    pub fn hardware(&self) -> Option<Hardware> {
        self.hardware
    }

    /// Returns `true` if the pool kept this decoder from an earlier task. It
    /// can still have pictures from that task, like a decoder after a seek.
    pub fn reused(&self) -> bool {
        self.reused
    }

    /// Marks the decoder as damaged, so that the pool closes it instead of
    /// keeping it. Call this after a decoding error.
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

/// The permission to decode one packet in the background. It counts against
/// the limit until it is dropped.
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
