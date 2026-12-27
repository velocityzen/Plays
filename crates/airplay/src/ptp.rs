//! A PTP follower, which gives the time for buffered sound.
//!
//! PTP is a protocol that keeps clocks on a network equal. The clock that all
//! others follow is called the master, and the speaker has it. The follower
//! listens for the messages of the speakers, and calculates how far each
//! master clock is ahead of the clock of this computer. If a master is silent,
//! the follower wakes it with two Announce messages.
//!
//! PTP uses the ports 319 and 320, and all streams share one follower. If
//! another program uses these ports, there is no buffered sound.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use network::clock::{self, Clock};
use network::lock;
use network::sync::Stop;

/// PTP's ports: Sync comes to the first, Announce and Follow_Up to the
/// second.
pub(crate) const EVENT_PORT: u16 = 319;
pub(crate) const GENERAL_PORT: u16 = 320;

/// Message types, in the low four bits of the first byte.
const FOLLOW_UP: u8 = 0x8;
const ANNOUNCE: u8 = 0xB;
/// The common header's length, and the lengths Follow_Up and Announce
/// need.
const HEADER: usize = 34;
const FOLLOW_UP_LENGTH: usize = HEADER + 10;
const ANNOUNCE_LENGTH: usize = HEADER + 30;
/// How long after the first Announce the second goes.
const SECOND_ANNOUNCE: Duration = Duration::from_millis(150);
/// How often the threads look up to see if they are to stop, and to send
/// an Announce that's due.
const POLL: Duration = Duration::from_millis(100);
/// How far a later sample that came slower pulls the time back, at most.
const MAX_PULLED_BACK: i128 = 2_500_000;
/// The first second of a master, when its samples are taken more readily.
const SETTLING: Duration = Duration::from_secs(1);

/// The identity of a PTP clock, which is an EUI-64 number.
pub type ClockId = u64;

/// Converts the id of a sender, which has the form of a MAC address, into a
/// clock identity.
///
/// The result contains the first three bytes, then `FF FE`, then the last
/// three bytes. Returns `None` if `mac` has another form.
pub fn clock_id(mac: &str) -> Option<ClockId> {
    let bytes: Vec<u8> = mac
        .split(':')
        .map(|byte| u8::from_str_radix(byte, 16).ok())
        .collect::<Option<_>>()?;
    let [a, b, c, d, e, f] = <[u8; 6]>::try_from(bytes).ok()?;
    Some(u64::from_be_bytes([a, b, c, 0xFF, 0xFE, d, e, f]))
}

/// The master clock of a speaker: its identity, and how far its time is ahead
/// of the time of this computer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Master {
    pub id: ClockId,
    /// Its time less ours, in nanoseconds, ours counted from the
    /// follower's start.
    offset: i128,
}

/// A time on a master clock, as AirPlay sends it. It has whole seconds, and a
/// fraction of a second in units of 1/2⁶⁴.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NetworkTime {
    pub seconds: u64,
    pub fraction: u64,
}

impl NetworkTime {
    pub(crate) fn from_nanos(nanos: u128) -> Self {
        let (seconds, rest) = (nanos / 1_000_000_000, nanos % 1_000_000_000);
        Self {
            seconds: seconds as u64,
            fraction: ((rest << 64) / 1_000_000_000) as u64,
        }
    }
}

/// A message's header, as far as following needs it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Header {
    pub kind: u8,
    /// Nanoseconds to add to the time it carries, as its correction field
    /// gives them in 2^-16ths.
    pub correction: i64,
    pub source: ClockId,
}

impl Header {
    pub(crate) fn parse(message: &[u8]) -> Option<Self> {
        if message.len() < HEADER {
            return None;
        }
        let correction = i64::from_be_bytes(message[8..16].try_into().ok()?);
        Some(Self {
            kind: message[0] & 0x0F,
            correction: correction >> 16,
            source: u64::from_be_bytes(message[20..28].try_into().ok()?),
        })
    }
}

/// The nanoseconds of the ten-byte timestamp at `at`: 48 bits of seconds
/// and 32 of nanoseconds.
fn timestamp(message: &[u8], at: usize) -> Option<u128> {
    let bytes = message.get(at..at + 10)?;
    let mut seconds = [0; 8];
    seconds[2..].copy_from_slice(&bytes[..6]);
    let nanos = u32::from_be_bytes(bytes[6..10].try_into().ok()?);
    Some(u128::from(u64::from_be_bytes(seconds)) * 1_000_000_000 + u128::from(nanos))
}

/// A Follow_Up's time: when its Sync left, on the master's clock, in
/// nanoseconds, corrected.
pub(crate) fn follow_up_time(message: &[u8]) -> Option<i128> {
    let header = Header::parse(message)?;
    if header.kind != FOLLOW_UP || message.len() < FOLLOW_UP_LENGTH {
        return None;
    }
    Some(timestamp(message, HEADER)? as i128 + i128::from(header.correction))
}

/// What an Announce says of the master: its first priority, and its
/// identity.
pub(crate) fn announced(message: &[u8]) -> Option<(u8, ClockId)> {
    let header = Header::parse(message)?;
    if header.kind != ANNOUNCE || message.len() < ANNOUNCE_LENGTH {
        return None;
    }
    let grandmaster = u64::from_be_bytes(message[53..61].try_into().ok()?);
    Some((message[47], grandmaster))
}

/// An Announce from `me` of priority `priority1`, as nqptp sends one to
/// wake a master: a clock of its own, from its internal oscillator.
pub(crate) fn announce(me: ClockId, priority1: u8, sequence: u16) -> [u8; ANNOUNCE_LENGTH] {
    let mut message = [0; ANNOUNCE_LENGTH];
    // transportSpecific 1, Announce; version 2; its length.
    message[0] = 0x10 | ANNOUNCE;
    message[1] = 0x02;
    message[2..4].copy_from_slice(&(ANNOUNCE_LENGTH as u16).to_be_bytes());
    message[6..8].copy_from_slice(&0x0408u16.to_be_bytes());
    message[20..28].copy_from_slice(&me.to_be_bytes());
    message[28..30].copy_from_slice(&32776u16.to_be_bytes());
    message[30..32].copy_from_slice(&sequence.to_be_bytes());
    message[32] = 0x05;
    message[33] = 0xFE;
    // Its UTC offset, its priorities and quality, itself as the
    // grandmaster, no steps, and the internal oscillator.
    message[44..46].copy_from_slice(&37u16.to_be_bytes());
    message[47] = priority1;
    message[48..52].copy_from_slice(&0xF8FE_436Au32.to_be_bytes());
    message[52] = 128;
    message[53..61].copy_from_slice(&me.to_be_bytes());
    message[63] = 0xA0;
    message
}

/// A Follow_Up from `source`, its Sync sent at `nanos` on its clock, as a
/// master sends it.
#[cfg(any(test, feature = "fake"))]
pub(crate) fn follow_up(source: ClockId, nanos: u128, sequence: u16) -> [u8; FOLLOW_UP_LENGTH] {
    let mut message = [0; FOLLOW_UP_LENGTH];
    message[0] = 0x10 | FOLLOW_UP;
    message[1] = 0x02;
    message[2..4].copy_from_slice(&(FOLLOW_UP_LENGTH as u16).to_be_bytes());
    message[20..28].copy_from_slice(&source.to_be_bytes());
    message[28..30].copy_from_slice(&1u16.to_be_bytes());
    message[30..32].copy_from_slice(&sequence.to_be_bytes());
    message[32] = 0x02;
    let seconds = (nanos / 1_000_000_000) as u64;
    message[34..40].copy_from_slice(&seconds.to_be_bytes()[2..]);
    let rest = (nanos % 1_000_000_000) as u32;
    message[40..44].copy_from_slice(&rest.to_be_bytes());
    message
}

/// The offset after `sample`, taken at `at`, from `previous`, which a
/// master has kept since `since`: the first as it is; then, as one that
/// came slower is likelier held up than the clock behind, one that puts
/// the time back only by a 256th of as much as 2.5 ms, and not at all in
/// its first second; one that puts it on, at once in its first second,
/// then by a 16th.
pub(crate) fn smoothed(
    previous: Option<(i128, Instant)>,
    sample: i128,
    at: Instant,
) -> (i128, Instant) {
    let Some((offset, since)) = previous else {
        return (sample, at);
    };
    let settling = at.saturating_duration_since(since) < SETTLING;
    let jitter = sample - offset;
    let moved = match (jitter < 0, settling) {
        (true, true) => 0,
        (true, false) => jitter.max(-MAX_PULLED_BACK) / 256,
        (false, true) => jitter,
        (false, false) => jitter / 16,
    };
    (offset + moved, since)
}

/// A speaker followed: by how many streams, whose master it says, and
/// that master's time, as far as it's been heard.
#[derive(Default)]
struct Peer {
    streams: usize,
    /// The last Announce's priority and grandmaster.
    announced: Option<(u8, ClockId)>,
    /// Its offset, and since when that master has been.
    offset: Option<(i128, Instant)>,
}

#[derive(Default)]
struct State {
    peers: HashMap<IpAddr, Peer>,
    /// Those waiting for a speaker's master.
    waiting: Vec<(IpAddr, clock::Sender<()>)>,
    /// The second Announce of each wakening: when it's due, and where.
    due: Vec<(Instant, SocketAddr, u8)>,
    sequence: u16,
}

impl State {
    fn master_of(&self, peer: IpAddr) -> Option<Master> {
        let peer = self.peers.get(&peer)?;
        let (_, id) = peer.announced?;
        let (offset, _) = peer.offset?;
        Some(Master { id, offset })
    }
}

struct Shared {
    clock: Clock,
    /// When ours is counted from.
    epoch: Instant,
    me: ClockId,
    /// Where Announces go on each speaker.
    peer_port: u16,
    general: UdpSocket,
    state: Mutex<State>,
}

impl Shared {
    fn nanos(&self, at: Instant) -> i128 {
        at.saturating_duration_since(self.epoch).as_nanos() as i128
    }

    /// What `message` from `from`, come at `at`, says: nothing from anyone
    /// not followed.
    fn heard(&self, from: SocketAddr, message: &[u8], at: Instant) {
        // As nqptp does: from a speaker's own PTP port alone.
        if from.port() != self.peer_port {
            return;
        }
        let mut state = lock(&self.state);
        let Some(peer) = state.peers.get_mut(&from.ip()) else {
            return;
        };
        if let Some((priority1, grandmaster)) = announced(message) {
            let new = peer.announced.is_none_or(|(_, was)| was != grandmaster);
            if new && peer.announced.is_some() {
                log::info!("airplay: {} follows another master now", from.ip());
                peer.offset = None;
            }
            peer.announced = Some((priority1, grandmaster));
            if new {
                self.wake(&mut state, from.ip(), priority1, at);
            }
        } else if let Some(sent) = follow_up_time(message)
            && peer.announced.is_some()
        {
            peer.offset = Some(smoothed(peer.offset, sent - self.nanos(at), at));
            let peer = from.ip();
            state.waiting.retain(|(waiting, tell)| {
                if *waiting == peer {
                    let _ = tell.send(());
                }
                *waiting != peer
            });
        }
    }

    /// Wake the master of `peer` that announced `priority1`: an Announce a
    /// step better than it now, and one a step worse shortly, so it
    /// answers with its own and its time.
    fn wake(&self, state: &mut State, peer: IpAddr, priority1: u8, at: Instant) {
        let to = SocketAddr::new(peer, self.peer_port);
        if let Some(better) = priority1.checked_sub(1) {
            self.send_announce(state, to, better);
        }
        state
            .due
            .push((at + SECOND_ANNOUNCE, to, priority1.saturating_add(1)));
    }

    fn send_announce(&self, state: &mut State, to: SocketAddr, priority1: u8) {
        state.sequence = state.sequence.wrapping_add(1);
        let message = announce(self.me, priority1, state.sequence);
        if let Err(err) = self.general.send_to(&message, to) {
            log::debug!("airplay: an Announce to {to}: {err}");
        }
    }

    /// Send the Announces due by now.
    fn send_due(&self) {
        let now = self.clock.now();
        let mut state = lock(&self.state);
        let due: Vec<_> = state.due.extract_if(.., |(at, ..)| *at <= now).collect();
        for (_, to, priority1) in due {
            self.send_announce(&mut state, to, priority1);
        }
    }
}

/// A PTP follower, which listens to one or more speakers.
pub struct Ptp {
    shared: Arc<Shared>,
    event: SocketAddr,
    stop: Arc<Stop>,
    threads: Vec<JoinHandle<()>>,
}

/// The follower the app's streams share, while any holds it.
static SHARED: Mutex<Weak<Ptp>> = Mutex::new(Weak::new());

impl Ptp {
    /// Returns the follower that all streams of this process share, on the
    /// ports 319 and 320.
    ///
    /// The first call starts it with the identity `me`. Returns `None` if the
    /// ports cannot be used.
    pub fn shared(me: ClockId) -> Option<Arc<Self>> {
        let mut shared = lock(&SHARED);
        if let Some(ptp) = shared.upgrade() {
            return Some(ptp);
        }
        let ports = (EVENT_PORT, GENERAL_PORT);
        match Self::listen(
            Clock::system(),
            me,
            Ipv4Addr::UNSPECIFIED.into(),
            ports,
            GENERAL_PORT,
        ) {
            Ok(ptp) => {
                let ptp = Arc::new(ptp);
                *shared = Arc::downgrade(&ptp);
                Some(ptp)
            }
            Err(err) => {
                log::info!("airplay: no PTP, so no buffered sound: ports 319 and 320: {err}");
                None
            }
        }
    }

    /// Starts a follower at the address `host`.
    ///
    /// `ports` contains the port for event messages and the port for general
    /// messages. `me` is the identity of the follower, and `clock` measures
    /// its time. The follower sends its Announce messages to `peer_port` on
    /// each speaker.
    ///
    /// # Errors
    ///
    /// Returns an error if a port cannot be used, or if a thread cannot start.
    pub fn listen(
        clock: Clock,
        me: ClockId,
        host: IpAddr,
        ports: (u16, u16),
        peer_port: u16,
    ) -> io::Result<Self> {
        let event = UdpSocket::bind((host, ports.0))?;
        let general = UdpSocket::bind((host, ports.1))?;
        for socket in [&event, &general] {
            socket.set_read_timeout(Some(POLL))?;
        }
        let event_at = event.local_addr()?;
        let shared = Arc::new(Shared {
            epoch: clock.now(),
            clock,
            me,
            peer_port,
            general: general.try_clone()?,
            state: Mutex::default(),
        });
        // Dropped, should a thread not start, it stops those that did.
        let mut ptp = Self {
            shared,
            event: event_at,
            stop: Arc::new(Stop::default()),
            threads: Vec::new(),
        };
        for (name, socket, sends) in [
            ("airplay ptp event", event, false),
            ("airplay ptp", general, true),
        ] {
            let (shared, stop) = (Arc::clone(&ptp.shared), Arc::clone(&ptp.stop));
            ptp.threads
                .push(thread::Builder::new().name(name.into()).spawn(move || {
                    let mut buffer = [0; 256];
                    while !stop.stopped() {
                        if sends {
                            shared.send_due();
                        }
                        let Ok((n, from)) = socket.recv_from(&mut buffer) else {
                            continue;
                        };
                        let at = shared.clock.now();
                        shared.heard(from, &buffer[..n], at);
                    }
                })?);
        }
        Ok(ptp)
    }

    /// Returns the two addresses where the follower listens. The first one is
    /// for Sync messages, and the second one is for Announce and Follow_Up
    /// messages.
    pub fn addresses(&self) -> (SocketAddr, SocketAddr) {
        let general = self.shared.general.local_addr().unwrap_or(self.event);
        (self.event, general)
    }

    /// Follows the speaker at the address `peer` until the returned value is
    /// dropped.
    pub fn follow(self: &Arc<Self>, peer: IpAddr) -> Following {
        lock(&self.shared.state)
            .peers
            .entry(peer)
            .or_default()
            .streams += 1;
        Following {
            ptp: Arc::clone(self),
            peer,
        }
    }
}

impl Drop for Ptp {
    fn drop(&mut self) {
        self.stop.stop();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// A speaker that a stream follows.
///
/// The follower stops listening to the speaker when the last of these values
/// for it is dropped.
pub struct Following {
    ptp: Arc<Ptp>,
    peer: IpAddr,
}

impl Following {
    /// Returns the master clock of the speaker, and waits for it if necessary.
    ///
    /// The wait ends at `read` plus `within`. For `read`, use a time from
    /// before the speaker got the request to share its clock. Returns `None`
    /// if the clock is silent until then.
    pub fn master_within(&self, read: Instant, within: Duration) -> Option<Master> {
        let shared = &self.ptp.shared;
        let told = {
            let mut state = lock(&shared.state);
            if let Some(master) = state.master_of(self.peer) {
                return Some(master);
            }
            let (tell, told) = clock::channel(&shared.clock);
            state.waiting.push((self.peer, tell));
            told
        };
        let _ = told.recv_within_from(read, within);
        lock(&shared.state).master_of(self.peer)
    }

    /// Returns the identity of the master clock, and its time at the moment
    /// `at`. Returns `None` if the follower does not hear the clock anymore.
    pub fn time_at(&self, at: Instant) -> Option<(ClockId, NetworkTime)> {
        let shared = &self.ptp.shared;
        let master = lock(&shared.state).master_of(self.peer)?;
        let nanos = u128::try_from(shared.nanos(at) + master.offset).ok()?;
        Some((master.id, NetworkTime::from_nanos(nanos)))
    }
}

impl Drop for Following {
    fn drop(&mut self) {
        let mut state = lock(&self.ptp.shared.state);
        if let Some(peer) = state.peers.get_mut(&self.peer) {
            peer.streams -= 1;
            if peer.streams == 0 {
                state.peers.remove(&self.peer);
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/ptp.rs"]
mod tests;
