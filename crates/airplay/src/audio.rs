//! Sends live sound to a speaker.
//!
//! The stream uses the best format that the speaker accepts and that this
//! program can encode. If the speaker refuses a format, the stream connects
//! again with the next lower one. It sends each packet at the time when it is
//! due, so the writer keeps the same speed as the speaker.
//!
//! There are three ways to send the packets:
//!
//! - AirPlay 2, realtime: each packet goes over UDP, encrypted with a key from
//!   the SETUP request.
//! - AirPlay 2, buffered: packets go over TCP ahead of time, with the same
//!   encryption. The speaker plays them at a time on its own PTP clock. PTP is
//!   a protocol that keeps clocks on a network equal. This way needs a speaker
//!   that supports it, and the PTP ports of this computer.
//! - AirPlay 1: packets go over UDP without encryption. If the speaker accepts
//!   only encrypted sound, they use AES, with a key from the ANNOUNCE request.

use std::collections::VecDeque;
use std::io::{ErrorKind, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use network::clock::Clock;
use network::events::Receiver;
use plist::{Dictionary, Value};

use crate::codec::{Encoder, Encoders, Format, Sound};
use crate::connection::{REPLY_TIMEOUT, Request};
use crate::credentials::Credentials;
use crate::crypto;
use crate::device::{Device, Features, Leaves, Redundancy, Shows};
use crate::error::{Error, Result};
use crate::now_playing::{self, NowPlaying};
use crate::ptp::{Following, Ptp};
use crate::rsa::PublicKey;
use crate::rtp::{self, CHANNELS};
use crate::session::{Control, Event, Sender, unsigned};

/// How far behind sending the speaker plays, in frames at `rate`: a
/// second and a half, which rides out the network.
pub(crate) fn latency(rate: u32) -> u32 {
    rate + rate / 2
}

/// The packets kept to send again.
const BACKLOG: usize = 1000;
/// The most requests for lost packets that are answered before each packet:
/// a speaker that asks without end isn't to hold up its own sound.
const MAX_ASKED: usize = 16;
/// The room for sound in a realtime packet that carries earlier frames: a
/// usual MTU, less the headers of IPv6 and UDP, the packet's own, and the
/// seal's tag and nonce.
const ROOM: usize = 1500 - 40 - 8 - 12 - 16 - 8;
/// How long a speaker's PTP clock has to say its time, once it's told we
/// follow it, before its sound goes in realtime instead.
const MASTER_WAIT: Duration = Duration::from_secs(3);
/// How long the speaker has to take buffered sound's connection.
const DATA_CONNECT: Duration = Duration::from_secs(5);
/// How long the speaker has to take a packet of buffered sound: one that
/// lost its power or its network takes none, and would be waited on for as
/// long as the system tries, which is minutes.
const DATA_STALL: Duration = REPLY_TIMEOUT;
/// How often a packet that waits to be taken looks whether it's still to go.
const DATA_LOOK: Duration = Duration::from_millis(100);
/// The lowest volume in dB, and silence.
const MIN_DB: f32 = -30.0;
const MUTED_DB: f32 = -144.0;

/// How the packets go.
#[derive(Clone)]
enum Encryption {
    /// Plain, to an AirPlay 1 speaker that takes it so.
    None,
    /// AirPlay 2: each packet sealed with the key sent in SETUP.
    Sealed([u8; 32]),
    /// AirPlay 1: each packet's whole blocks in AES-128 CBC, each packet
    /// from the IV; the ANNOUNCE gives both, the key wrapped for the
    /// speaker.
    Aes {
        key: [u8; crypto::BLOCK],
        iv: [u8; crypto::BLOCK],
    },
}

/// Converts a volume from 0.0 to 1.0 into the decibels that AirPlay uses. The
/// range is -30 to 0, and -144 means silence.
pub fn volume_db(volume: f32, muted: bool) -> f32 {
    if muted || volume <= 0.0 {
        MUTED_DB
    } else {
        MIN_DB - MIN_DB * volume.min(1.0)
    }
}

/// What samples are scaled by to play at `volume`, 0 to 1, as a speaker
/// set to it does.
fn gain(volume: f32) -> f32 {
    let db = volume_db(volume, false);
    if db < MIN_DB {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

/// Converts decibels into a volume from 0.0 to 1.0.
pub fn volume_from_db(db: f32) -> f32 {
    if db < MIN_DB {
        0.0
    } else {
        (1.0 - db / MIN_DB).min(1.0)
    }
}

/// A stream of live sound to one speaker.
pub struct AudioStream {
    control: Control,
    transport: Transport,
    encryption: Encryption,
    sound: Sound,
    /// What codes it, if the crate doesn't.
    encoder: Option<Box<dyn Encoder>>,
    ssrc: u32,
    /// The next packet's sequence number: in 16 bits in realtime, in 24
    /// buffered.
    seq: u32,
    /// RTP time of the next frame.
    timestamp: u32,
    /// Packets sealed, for their nonces.
    sealed: u64,
    /// How the speaker takes realtime sound again, and, where packets carry
    /// earlier ones' frames, those of the last few, each with its RTP time,
    /// the last one first.
    redundancy: Redundancy,
    earlier: VecDeque<(u32, Vec<u8>)>,
    /// Samples short of a packet.
    pending: Vec<f32>,
    /// When the stream started, on its clock and on NTP's, and the frames
    /// sent since.
    started: Option<(Instant, u64)>,
    sent: u64,
    /// The speaker's own delay, when it says.
    output_latency: u32,
    /// What the speaker leaves to us of how loud it plays, and the volume
    /// its samples are scaled to, 0 to 1: full where it leaves nothing.
    leaves: Leaves,
    level: f32,
    /// What it shows of what plays, and how it's told; less what it
    /// turned down.
    shows: Shows,
    /// What it was told plays, as MediaRemote's item, if it was, and in
    /// which playback state.
    shown: Option<NowPlaying>,
    item: Option<String>,
    state: Option<u64>,
    /// Whether a speaker told as MediaRemote does was told the commands it
    /// may ask for.
    offered: bool,
    /// Set once nobody waits for it to play on: a packet that the speaker
    /// doesn't take is then given up.
    unwanted: Arc<AtomicBool>,
}

/// How the packets go.
enum Transport {
    /// Each over UDP as it's due, kept to send again when the speaker
    /// asks, with sync packets that say when it plays.
    Realtime {
        data: UdpSocket,
        /// Ours, for sync packets out and resend requests in.
        control_socket: UdpSocket,
        receiver_control: SocketAddr,
        since_sync: u64,
        /// The last packets sent, by sequence number: one after another,
        /// the oldest first.
        backlog: VecDeque<(u16, Vec<u8>)>,
    },
    /// Each over TCP after its length, as it's due, the speaker told when
    /// to play them on its PTP clock, which is followed while it plays.
    Buffered {
        data: TcpStream,
        following: Following,
        /// The control port SETUP named, held while the stream is.
        _control_socket: UdpSocket,
    },
}

/// How buffered sound is timed, where a speaker takes it: by its PTP
/// clock, which `ptp` follows, told of its peers by SETPEERSX if
/// `extended`.
struct Timing {
    ptp: Arc<Ptp>,
    extended: bool,
}

/// Why a format didn't go.
enum Attempt {
    /// The speaker turned it down: the next one down may go.
    Refused(Error),
    /// Anything else, which another format wouldn't change.
    Failed(Error),
}

impl From<Error> for Attempt {
    fn from(err: Error) -> Self {
        Self::Failed(err)
    }
}

impl From<std::io::Error> for Attempt {
    fn from(err: std::io::Error) -> Self {
        Self::Failed(err.into())
    }
}

/// `err`, from a request that names the format: a refusal of it, unless
/// it's of the sender (401, 403, 470) or the speaker's busy (453).
fn turned_down(err: Error) -> Attempt {
    match err {
        Error::Status { status, .. }
            if (400..600).contains(&status) && !matches!(status, 401 | 403 | 453 | 470) =>
        {
            Attempt::Refused(err)
        }
        err => Attempt::Failed(err),
    }
}

/// `listed`, from `start` down, if any of them are that far down; all of
/// them if none is.
fn starting_at<T>(listed: Vec<(Sound, T)>, start: Option<Sound>) -> Vec<(Sound, T)> {
    let Some(start) = start.and_then(Sound::rank) else {
        return listed;
    };
    if listed.iter().any(|(sound, _)| sound.rank() >= Some(start)) {
        listed
            .into_iter()
            .filter(|(sound, _)| sound.rank() >= Some(start))
            .collect()
    } else {
        listed
    }
}

/// The formats of `realtime` and `buffered` as they go, the best first:
/// each buffered, then in realtime, as listed.
fn sounds(realtime: &[Format], buffered: &[Format]) -> Vec<Sound> {
    Format::ALL
        .into_iter()
        .flat_map(|format| {
            [
                buffered.contains(&format).then(|| Sound::buffered(format)),
                realtime.contains(&format).then(|| Sound::realtime(format)),
            ]
        })
        .flatten()
        .collect()
}

/// `listed`, each with what codes it if the crate doesn't: those
/// `encoders` has nothing for left out.
fn coded(listed: Vec<Sound>, encoders: Encoders<'_>) -> Vec<(Sound, Option<Box<dyn Encoder>>)> {
    listed
        .into_iter()
        .filter_map(|sound| {
            if sound.format.coded_here() {
                return Some((sound, None));
            }
            let encoder = encoders(sound.format);
            if encoder.is_none() {
                log::debug!("airplay: nothing here codes {}", sound.format);
            }
            Some((sound, Some(encoder?)))
        })
        .collect()
}

/// What a speaker says of itself in `GET /info`, if it answers.
fn info_of(control: &Control) -> Option<Dictionary> {
    control
        .exchange(Request::rtsp("GET", "/info"))
        .and_then(|answer| answer.dictionary())
        .inspect_err(|err| log::debug!("airplay: a speaker didn't say its formats: {err}"))
        .ok()
}

/// Returns the follower of the clock of a speaker, or `None` if there is none.
///
/// It is called only for a speaker that takes buffered sound, so the caller can
/// start the follower then.
pub type Follower<'a> = &'a dyn Fn() -> Option<Arc<Ptp>>;

impl AudioStream {
    /// Connects to `device`, and sets up a stream in the best format that it
    /// accepts and that this crate can encode.
    ///
    /// The returned channel gets the events of the session. The speaker is
    /// silent until you call [`write`](Self::write). The stream is never
    /// buffered.
    ///
    /// # Errors
    ///
    /// Returns an error if the speaker cannot be reached, refuses the pairing,
    /// or refuses all formats.
    pub fn connect(
        device: &Device,
        credentials: Option<&Credentials>,
        sender: &Sender,
    ) -> Result<(Self, Receiver<Event>)> {
        Self::connect_from(device, credentials, sender, None, &|_| None, &|| None)
    }

    /// Connects in the same way as [`connect`](Self::connect), with control
    /// over the formats.
    ///
    /// `start` is the best format to try, for example the one that worked the
    /// last time. `None` starts with the best format that the speaker accepts.
    /// `encoders` adds formats that this crate cannot encode itself.
    ///
    /// The stream is buffered if the speaker supports it and `follower` gives
    /// a follower of its clock.
    ///
    /// # Errors
    ///
    /// Returns an error in the same cases as [`connect`](Self::connect).
    pub fn connect_from(
        device: &Device,
        credentials: Option<&Credentials>,
        sender: &Sender,
        start: Option<Sound>,
        encoders: Encoders<'_>,
        follower: Follower<'_>,
    ) -> Result<(Self, Receiver<Event>)> {
        Self::timed_by(
            device,
            credentials,
            sender,
            start,
            encoders,
            Clock::system(),
            follower,
        )
    }

    /// Connects in the same way as [`connect_from`](Self::connect_from), but
    /// measures time with `clock`.
    ///
    /// The clock controls when each packet is due, and how long the speaker
    /// can take to answer. The stream is never buffered.
    ///
    /// # Errors
    ///
    /// Returns an error in the same cases as [`connect`](Self::connect).
    #[cfg(any(test, feature = "fake"))]
    pub fn connect_with_clock(
        device: &Device,
        credentials: Option<&Credentials>,
        sender: &Sender,
        start: Option<Sound>,
        encoders: Encoders<'_>,
        clock: Clock,
    ) -> Result<(Self, Receiver<Event>)> {
        Self::timed_by(device, credentials, sender, start, encoders, clock, &|| {
            None
        })
    }

    /// Connects in the same way as
    /// [`connect_with_clock`](Self::connect_with_clock), but also allows
    /// buffered sound, with the time from `ptp`.
    ///
    /// # Errors
    ///
    /// Returns an error in the same cases as [`connect`](Self::connect).
    #[cfg(any(test, feature = "fake"))]
    pub fn connect_following(
        device: &Device,
        credentials: Option<&Credentials>,
        sender: &Sender,
        start: Option<Sound>,
        encoders: Encoders<'_>,
        clock: Clock,
        ptp: &Arc<Ptp>,
    ) -> Result<(Self, Receiver<Event>)> {
        let follower = || Some(Arc::clone(ptp));
        Self::timed_by(
            device,
            credentials,
            sender,
            start,
            encoders,
            clock,
            &follower,
        )
    }

    /// The formats it lists that are coded here or by `encoders`, the best
    /// first, from `start` down: tried in turn, each on a connection of its
    /// own, till one is taken, buffered before realtime where it takes
    /// both and `follower` gives what follows its clock. Only a refusal of
    /// the format, or of its buffering, goes on to the next.
    fn timed_by(
        device: &Device,
        credentials: Option<&Credentials>,
        sender: &Sender,
        start: Option<Sound>,
        encoders: Encoders<'_>,
        clock: Clock,
        follower: Follower<'_>,
    ) -> Result<(Self, Receiver<Event>)> {
        if !device.plays_audio() {
            return Err(Error::protocol("it doesn't play sound"));
        }
        let neither = || {
            Error::protocol(format!(
                "it takes sound only in codecs {:?}, none of which Plays sends",
                device.codecs
            ))
        };
        let by_codecs = Format::for_codecs(&device.codecs);
        // AirPlay 1 speakers list theirs in `cn` alone: told nothing if
        // there's none to send them.
        if !device.airplay2() && coded(sounds(&by_codecs, &[]), encoders).is_empty() {
            return Err(neither());
        }
        // AirPlay 1's encryptions (`et`): 0 none, 1 RSA; the rest are
        // FairPlay's and MFi's, which this doesn't do.
        let encryption = if device.airplay2() {
            Encryption::Sealed(rand::random())
        } else if device.encryptions.is_empty() || device.encryptions.contains(&0) {
            Encryption::None
        } else if device.encryptions.contains(&1) {
            Encryption::Aes {
                key: rand::random(),
                iv: rand::random(),
            }
        } else {
            return Err(Error::protocol(
                "it takes AirPlay 1 sound only in FairPlay or MFi encryption, which isn't supported",
            ));
        };
        // Each connection names where the speaker asks, if anywhere.
        let connect = || {
            let (mut control, events) = Control::connect(device, credentials, clock.clone())?;
            if let Some(remote) = &sender.remote {
                control.answer_to(remote);
            }
            Ok::<_, Error>((control, events))
        };
        let mut connected = Some(connect()?);
        let (realtime, buffered) = match &connected {
            Some((control, _)) if device.airplay2() => {
                let info = info_of(control);
                let listed = |list: fn(&Dictionary) -> Option<Vec<Format>>| {
                    info.as_ref()
                        .and_then(list)
                        .filter(|listed| !listed.is_empty())
                };
                let realtime = listed(Format::listed_in).unwrap_or(by_codecs);
                (realtime, listed(Format::buffered_in).unwrap_or_default())
            }
            _ => (by_codecs, Vec::new()),
        };
        // Buffered where it takes it, over IPv4, where PTP's followed here.
        let timing = match &connected {
            Some((control, _))
                if device.takes_buffered() && !buffered.is_empty() && control.remote.is_ipv4() =>
            {
                follower().map(|ptp| Timing {
                    ptp,
                    extended: device.features.has(Features::PEERS_EXTENDED),
                })
            }
            _ => None,
        };
        let buffered = if timing.is_some() {
            buffered
        } else {
            Vec::new()
        };
        let listed = coded(sounds(&realtime, &buffered), encoders);
        if listed.is_empty() {
            return Err(neither());
        }
        let mut refused = None;
        for (sound, encoder) in starting_at(listed, start) {
            let (control, events) = match connected.take() {
                Some(connected) => connected,
                None => connect()?,
            };
            let timing = timing.as_ref().filter(|_| sound.buffered);
            match Self::open(control, encryption.clone(), sender, sound, encoder, timing) {
                Ok(mut stream) => {
                    stream.shows = device.shows();
                    stream.redundancy = device.redundancy();
                    stream.leaves = device.leaves;
                    return Ok((stream, events));
                }
                Err(Attempt::Refused(err)) => {
                    log::info!("airplay: {} turned down {sound}: {err}", device.name);
                    refused = Some(err);
                }
                Err(Attempt::Failed(err)) => return Err(err),
            }
        }
        Err(refused.unwrap_or_else(neither))
    }

    /// Set up a stream in `sound` on `control`, coded by `encoder` if the
    /// crate doesn't, and start it: buffered, timed as `timing` says.
    fn open(
        mut control: Control,
        encryption: Encryption,
        sender: &Sender,
        sound: Sound,
        encoder: Option<Box<dyn Encoder>>,
        timing: Option<&Timing>,
    ) -> std::result::Result<Self, Attempt> {
        let format = sound.format;
        let (transport, output_latency, seq) = match (&encryption, timing) {
            (Encryption::Sealed(key), Some(timing)) => {
                let transport = buffered(&mut control, sender, *key, format, timing)?;
                (
                    transport,
                    0,
                    rtp::FIRST_BUFFERED | u32::from(rand::random::<u16>()),
                )
            }
            _ => {
                let (transport, output_latency) =
                    realtime(&mut control, &encryption, sender, format)?;
                (transport, output_latency, u32::from(rand::random::<u16>()))
            }
        };
        let mut stream = Self {
            control,
            transport,
            encryption,
            sound,
            encoder,
            // A buffered packet's SSRC names its format; a realtime one's is
            // any.
            ssrc: (sound.buffered.then_some(format))
                .and_then(Format::buffered_ssrc)
                .unwrap_or_else(rand::random),
            seq,
            timestamp: latency(format.rate()),
            sealed: 0,
            redundancy: Redundancy::None,
            earlier: VecDeque::new(),
            pending: Vec::new(),
            started: None,
            sent: 0,
            output_latency,
            leaves: Leaves::default(),
            level: 1.0,
            shows: Shows::default(),
            shown: None,
            item: None,
            state: None,
            offered: false,
            unwanted: Arc::default(),
        };
        stream.record().map_err(turned_down)?;
        Ok(stream)
    }

    /// Where the next frame starts, for RECORD and FLUSH.
    fn rtp_info(&self) -> String {
        format!("seq={};rtptime={}", self.seq, self.timestamp)
    }

    fn record(&mut self) -> Result<()> {
        let uri = self.control.uri();
        self.control.exchange(
            Request::rtsp("RECORD", uri)
                .header("Range", "npt=0-")
                .header("RTP-Info", self.rtp_info()),
        )?;
        Ok(())
    }

    /// Returns the format of the stream.
    pub fn format(&self) -> Format {
        self.sound.format
    }

    /// Returns the format of the stream, and whether it is buffered.
    pub fn sound(&self) -> Sound {
        self.sound
    }

    /// Returns the clock that the stream uses.
    pub fn clock(&self) -> &Clock {
        self.control.clock()
    }

    /// Returns the time between writing a frame and hearing it.
    ///
    /// It includes the buffer of the speaker, the delay that the speaker
    /// reports, and the delay of the encoder.
    pub fn latency(&self) -> Duration {
        let rate = self.format().rate();
        let delay = self.encoder.as_ref().map_or(0, |encoder| encoder.delay());
        frames(u64::from(latency(rate) + self.output_latency + delay), rate)
    }

    /// Returns the number of frames that were written since the start of the
    /// stream, or since the last flush.
    pub fn frames(&self) -> u64 {
        self.sent + (self.pending.len() / CHANNELS) as u64
    }

    /// Sets a flag that stops [`write`](Self::write) early.
    ///
    /// Set the flag to `true` from another thread to stop the stream while
    /// `write` waits for a speaker that does not accept a packet. Without the
    /// flag, `write` waits until the time of the packet is over.
    pub fn set_cancel_flag(&mut self, unwanted: Arc<AtomicBool>) {
        self.unwanted = unwanted;
    }

    /// Returns the time when frame number `frame` is heard, on the clock of
    /// the stream.
    ///
    /// The count starts at the start of the stream, or at the last flush.
    /// Returns `None` if nothing was sent since then.
    pub fn heard_at(&self, frame: u64) -> Option<Instant> {
        let (started, _) = self.started?;
        Some(started + frames(frame, self.format().rate()) + self.latency())
    }

    /// Sends interleaved stereo samples from -1.0 to 1.0, at the sample rate
    /// of [`format`](Self::format).
    ///
    /// This method blocks until each packet is due, so the caller keeps the
    /// same speed as the speaker. Samples that do not fill a packet wait for
    /// the next call. If the speaker leaves the volume to the sender, the
    /// samples are scaled first.
    ///
    /// This method also sends the packets again that the speaker lost and asks
    /// for. Between two calls, the speaker does not get them. Write silence in
    /// a pause and after the end, until the speaker has played everything.
    ///
    /// # Errors
    ///
    /// Returns an error if a sample cannot be encoded, or if the speaker is
    /// gone.
    pub fn write(&mut self, samples: &[f32]) -> Result<()> {
        let gain = gain(self.level);
        self.pending
            .extend(samples.iter().map(|sample| sample * gain));
        let packet = self.format().frames() * CHANNELS;
        while self.pending.len() >= packet {
            let samples: Vec<f32> = self.pending.drain(..packet).collect();
            self.send(&samples)?;
        }
        Ok(())
    }

    fn send(&mut self, samples: &[f32]) -> Result<()> {
        let first = self.started.is_none();
        let format = self.format();
        let rate = format.rate();
        let clock = self.control.clock();
        let (started, started_ntp) = *self
            .started
            .get_or_insert_with(|| (clock.now(), rtp::ntp_now()));
        if first && let Transport::Buffered { following, .. } = &self.transport {
            let at = started + frames(latency(rate).into(), rate);
            let (timeline, time) = following
                .time_at(at)
                .ok_or_else(|| Error::protocol("the speaker's PTP clock went quiet"))?;
            let mut anchor = Dictionary::new();
            anchor.insert("rate".into(), int(1));
            anchor.insert("rtpTime".into(), int(self.timestamp.into()));
            anchor.insert("networkTimeSecs".into(), int(time.seconds));
            anchor.insert("networkTimeFrac".into(), int(time.fraction));
            anchor.insert("networkTimeTimelineID".into(), int(timeline));
            anchor.insert("networkTimeFlags".into(), int(0));
            self.set_rate_anchor_time(anchor)?;
        }
        self.control
            .clock()
            .sleep_until(started + frames(self.sent, rate));
        let packet = self.packet(samples, first)?;
        let n = (samples.len() / CHANNELS) as u64;
        match &mut self.transport {
            Transport::Realtime {
                data,
                control_socket,
                receiver_control,
                since_sync,
                backlog,
            } => {
                send_again(control_socket, backlog, receiver_control.ip());
                if first || *since_sync >= u64::from(rate) {
                    let sync = rtp::sync(
                        first,
                        self.timestamp,
                        latency(rate),
                        rtp::ntp_after(started_ntp, self.sent, rate),
                    );
                    control_socket.send_to(&sync, *receiver_control)?;
                    *since_sync = 0;
                }
                // Before this one, so a speaker that lost it has it as this
                // one comes; not one from before a flush.
                if self.redundancy == Redundancy::Repeated
                    && !first
                    && let Some((_, before)) = backlog.back()
                {
                    data.send(before)?;
                }
                data.send(&packet)?;
                if backlog.len() == BACKLOG {
                    backlog.pop_front();
                }
                backlog.push_back((self.seq as u16, packet));
                *since_sync += n;
                self.seq = (self.seq + 1) & u32::from(u16::MAX);
            }
            Transport::Buffered { data, .. } => {
                // Its length counts its own two bytes.
                let length = u16::try_from(packet.len() + 2)
                    .map_err(|_| Error::protocol("a packet past 64 KiB"))?;
                let packet = [&length.to_be_bytes()[..], &packet].concat();
                let clock = self.control.clock();
                let until = clock.now() + DATA_STALL;
                let up = || {
                    self.unwanted.load(Ordering::Relaxed)
                        || self.control.gone()
                        || clock.now() >= until
                };
                write_unless(data, &packet, up).inspect_err(|_| self.control.lost())?;
                self.seq = (self.seq + 1) & rtp::BUFFERED_SEQ;
            }
        }
        self.timestamp = self.timestamp.wrapping_add(n as u32);
        self.sent += n;
        Ok(())
    }

    /// The next packet, of `samples`, coded and encrypted, the `first`
    /// since the stream started or was flushed.
    fn packet(&mut self, samples: &[f32], first: bool) -> Result<Vec<u8>> {
        let format = self.format();
        let channelled = format.channelled(samples);
        let frame = match &mut self.encoder {
            Some(encoder) => encoder
                .encode(&channelled)
                .map_err(|why| Error::protocol(format!("coding {format}: {why}")))?,
            None => format.encode(&channelled),
        };
        let (seq, timestamp, ssrc) = (self.seq, self.timestamp, self.ssrc);
        // Before the frame, what goes in the clear.
        let (header, clear, mut payload) = match &self.transport {
            Transport::Realtime { .. } if self.redundancy == Redundancy::Carried => {
                if first {
                    self.earlier.clear();
                }
                let earlier = (self.earlier.iter()).map(|(time, frame)| (*time, frame.as_slice()));
                let (clear, payload) = rtp::redundant(&frame, timestamp, earlier, ROOM);
                self.earlier.truncate(rtp::EARLIER - 1);
                self.earlier.push_front((timestamp, frame));
                let header = rtp::redundant_header(first, seq as u16, timestamp, ssrc);
                (header, clear, payload)
            }
            Transport::Realtime { .. } => {
                let header = rtp::audio_header(first, seq as u16, timestamp, ssrc);
                (header, Vec::new(), frame)
            }
            Transport::Buffered { .. } => {
                let header = rtp::buffered_header(seq, timestamp, ssrc);
                (header, Vec::new(), frame)
            }
        };
        let mut packet = [&header[..], &clear].concat();
        match &self.encryption {
            Encryption::Sealed(key) => {
                let nonce = self.sealed.to_le_bytes();
                self.sealed += 1;
                packet.extend(crypto::seal(key, nonce, &header[4..12], &payload));
                packet.extend_from_slice(&nonce);
            }
            Encryption::Aes { key, iv } => {
                crypto::cbc_encrypt(key, iv, &mut payload);
                packet.extend(payload);
            }
            Encryption::None => packet.extend(payload),
        }
        Ok(packet)
    }

    /// Tell the speaker when to play buffered sound from, and how fast:
    /// `anchor`'s rate, 0 to hold it.
    fn set_rate_anchor_time(&self, anchor: Dictionary) -> Result<()> {
        let uri = self.control.uri();
        self.control
            .exchange(Request::rtsp("SETRATEANCHORTIME", uri).plist(Value::Dictionary(anchor)))?;
        Ok(())
    }

    /// Removes all sound that the speaker did not play yet. Call this for a
    /// pause or a seek.
    ///
    /// Samples that do not fill a packet are also removed. The next
    /// [`write`](Self::write) starts again.
    ///
    /// # Errors
    ///
    /// Returns an error if the speaker refuses, does not answer in time, or is
    /// gone.
    pub fn flush(&mut self) -> Result<()> {
        self.pending.clear();
        let uri = self.control.uri();
        match &self.transport {
            Transport::Realtime { .. } => {
                self.control.exchange(
                    Request::rtsp("FLUSH", uri)
                        .header("Range", "npt=0-")
                        .header("RTP-Info", self.rtp_info()),
                )?;
            }
            Transport::Buffered { .. } => {
                let mut held = Dictionary::new();
                held.insert("rate".into(), int(0));
                self.set_rate_anchor_time(held)?;
                // All before the next packet.
                let mut flush = Dictionary::new();
                flush.insert("flushUntilSeq".into(), int(self.seq.into()));
                flush.insert("flushUntilTS".into(), int(self.timestamp.into()));
                self.control.exchange(
                    Request::rtsp("FLUSHBUFFERED", uri).plist(Value::Dictionary(flush)),
                )?;
            }
        }
        self.started = None;
        self.sent = 0;
        Ok(())
    }

    /// Changes the volume, from 0.0 to 1.0, or mutes the speaker.
    ///
    /// Some speakers leave the volume or the muting to the sender. In this
    /// case, the change applies to the samples of the next
    /// [`write`](Self::write).
    ///
    /// # Errors
    ///
    /// Returns an error if the speaker refuses, does not answer in time, or is
    /// gone.
    pub fn set_volume(&mut self, volume: f32, muted: bool) -> Result<()> {
        let volume = if muted { 0.0 } else { volume };
        self.note_speaker_volume(volume);
        if self.leaves.volume {
            return Ok(());
        }
        let mut db = volume_db(volume, false);
        if self.leaves.mute {
            db = db.max(MIN_DB);
        }
        let uri = self.control.uri();
        self.control.exchange(
            Request::rtsp("SET_PARAMETER", uri).parameters(format!("volume: {db:.6}\r\n")),
        )?;
        Ok(())
    }

    /// Tells the stream that the user changed the volume on the speaker
    /// itself. Call this after [`Event::Volume`].
    ///
    /// If the speaker leaves the volume or the muting to the sender, the next
    /// samples are scaled. Returns `true` in this case.
    pub fn note_speaker_volume(&mut self, volume: f32) -> bool {
        let level = self.leaves.level(volume);
        self.level = level.unwrap_or(1.0);
        level.is_some()
    }

    /// Returns the volume of the speaker, from 0.0 to 1.0.
    ///
    /// This method asks the speaker. If the speaker leaves the volume to the
    /// sender, it returns the last value that was set.
    ///
    /// # Errors
    ///
    /// Returns an error if the speaker refuses, does not answer in time, or is
    /// gone.
    pub fn volume(&mut self) -> Result<f32> {
        if self.leaves.volume {
            return Ok(self.level);
        }
        let uri = self.control.uri();
        let answer = self
            .control
            .exchange(Request::rtsp("GET_PARAMETER", uri).parameters("volume\r\n".into()))?;
        let text = String::from_utf8_lossy(&answer.body);
        text.split_once(':')
            .and_then(|(_, db)| db.trim().parse::<f32>().ok())
            .map(volume_from_db)
            .ok_or_else(|| Error::protocol(format!("a volume of {text:?}")))
    }

    /// Tells the speaker what plays, so that it can show it. `None` means that
    /// nothing plays.
    ///
    /// Only changes are sent, and only the kinds of information that the
    /// speaker shows ([`Device::shows`]). If the speaker refuses one kind, it
    /// is not sent again. Some speakers have no way to remove the information,
    /// and continue to show it after `None`.
    ///
    /// # Errors
    ///
    /// Returns an error if the speaker does not answer in time, or is gone. A
    /// refusal is not an error.
    pub fn show(&mut self, now: Option<&NowPlaying>) -> Result<()> {
        if self.shows.media_remote {
            match self.show_by_media_remote(now) {
                Err(Error::Status { request, status }) => {
                    log::info!(
                        "airplay: MediaRemote's now playing turned down ({request}: {status}), \
                         so told by SET_PARAMETER"
                    );
                    self.shows.media_remote = false;
                    self.shown = None;
                }
                shown => {
                    self.shown = now.cloned();
                    return shown;
                }
            }
        }
        let shown = self.show_by_parameters(now);
        self.shown = now.cloned();
        shown
    }

    /// As MediaRemote tells it: a new item, all of it, as the title,
    /// artist, album or cover changes; else where it is, as that changes;
    /// and whether it plays, as that changes.
    fn show_by_media_remote(&mut self, now: Option<&NowPlaying>) -> Result<()> {
        let at = self.control.clock().now();
        let Some(now) = now else {
            if self.item.take().is_some() {
                let info = now_playing::now_playing_info(Dictionary::new(), true);
                self.post_command(info)?;
            }
            return self.tell_state(now_playing::STOPPED);
        };
        let before = self.shown.as_ref();
        let item = match &self.item {
            Some(item) if !now.listing_differs(before) && !now.artwork_differs(before) => {
                now.progress_differs(before).then(|| item.clone())
            }
            _ => {
                if !self.offered {
                    self.post_command(now_playing::supported_commands())?;
                    self.offered = true;
                }
                let item = pairing::hex::uuid();
                self.item = Some(item.clone());
                let info = now_playing::info(now, &item, true, at, SystemTime::now());
                self.post_command(now_playing::now_playing_info(info, true))?;
                None
            }
        };
        if let Some(item) = item {
            let info = now_playing::info(now, &item, false, at, SystemTime::now());
            self.post_command(now_playing::now_playing_info(info, false))?;
        }
        let state = match now.playing {
            true => now_playing::PLAYING,
            false => now_playing::PAUSED,
        };
        self.tell_state(state)
    }

    /// Tell MediaRemote's playback state, unless it's been told it.
    fn tell_state(&mut self, state: u64) -> Result<()> {
        if self.state != Some(state) {
            self.post_command(now_playing::playback_state(state))?;
            self.state = Some(state);
        }
        Ok(())
    }

    fn post_command(&self, message: Value) -> Result<()> {
        self.control
            .exchange(Request::rtsp("POST", "/command").plist(message))?;
        Ok(())
    }

    /// By SET_PARAMETER, each kind the speaker lists, as it changes: the
    /// title, artist and album, the cover, and the progress, which goes
    /// with each new title too. Each holds from the RTP time heard now.
    fn show_by_parameters(&mut self, now: Option<&NowPlaying>) -> Result<()> {
        let Some(now) = now else {
            return Ok(());
        };
        let before = self.shown.as_ref();
        let (rtptime, at) = self.heard_now();
        let new_title = now.listing_differs(before);
        if self.shows.listing && new_title {
            let listing = now_playing::listing(now);
            let sent = self.set_parameter("application/x-dmap-tagged", listing, rtptime);
            self.shows.listing = taken(sent)?;
        }
        if self.shows.artwork
            && now.artwork_differs(before)
            && let Some(artwork) = &now.artwork
        {
            let sent = self.set_parameter(artwork.kind, artwork.bytes.to_vec(), rtptime);
            self.shows.artwork = taken(sent)?;
        }
        if self.shows.progress
            && (new_title || now.progress_differs(before))
            && let Some(progress) = &now.progress
        {
            let rate = self.format().rate();
            let text = now_playing::progress_text(progress.in_rtp(rtptime, at, rate));
            let sent = self.set_parameter("text/parameters", text.into_bytes(), rtptime);
            self.shows.progress = taken(sent)?;
        }
        Ok(())
    }

    fn set_parameter(&self, kind: &str, body: Vec<u8>, rtptime: u32) -> Result<()> {
        let uri = self.control.uri();
        self.control.exchange(
            Request::rtsp("SET_PARAMETER", uri)
                .header("RTP-Info", format!("rtptime={rtptime}"))
                .body(kind, body),
        )?;
        Ok(())
    }

    /// The RTP time of the frame heard now, and when it's heard: the first
    /// frame since it started, as it's heard, till then; the last sent, if
    /// all that's sent is heard.
    fn heard_now(&self) -> (u32, Instant) {
        let now = self.control.clock().now();
        let Some((started, _)) = self.started else {
            return (self.timestamp, now + self.latency());
        };
        let rate = self.format().rate();
        let first = self.timestamp.wrapping_sub(self.sent as u32);
        let heard_from = started + self.latency();
        let heard = now.checked_duration_since(heard_from).map_or(0, |since| {
            ((since.as_secs_f64() * f64::from(rate)) as u64).min(self.sent)
        });
        (
            first.wrapping_add(heard as u32),
            heard_from + frames(heard, rate),
        )
    }

    /// Ends the stream.
    pub fn stop(self) {
        self.control.stop();
    }
}

/// Whether what was `sent` was taken: what the speaker turned down it
/// isn't told again, but anything else that went wrong is an error.
fn taken(sent: Result<()>) -> Result<bool> {
    match sent {
        Ok(()) => Ok(true),
        Err(Error::Status { request, status }) => {
            log::info!("airplay: {request} turned down ({status}), so not sent again");
            Ok(false)
        }
        Err(err) => Err(err),
    }
}

/// Answer what the speaker at `receiver` asked for on `socket` by now, out of
/// `backlog`.
fn send_again(socket: &UdpSocket, backlog: &VecDeque<(u16, Vec<u8>)>, receiver: IpAddr) {
    // Waited for, a request would hold up the packet that's due.
    if socket.set_nonblocking(true).is_err() {
        return;
    }
    let mut buffer = [0; 64];
    for _ in 0..MAX_ASKED {
        let Ok((n, from)) = socket.recv_from(&mut buffer) else {
            break;
        };
        for packet in resends_for(backlog, receiver, from, &buffer[..n]) {
            // One that doesn't go is lost once more, and asked for again.
            let _ = socket.send_to(&packet, from);
        }
    }
    let _ = socket.set_nonblocking(false);
}

/// The packets to send again for a resend request from `from`: none to
/// anyone but the receiver, and of those it asks for, the ones still kept,
/// in the order asked. Each is found by how far it is from the oldest kept,
/// as the backlog holds one sequence number after another.
fn resends_for(
    backlog: &VecDeque<(u16, Vec<u8>)>,
    receiver: IpAddr,
    from: SocketAddr,
    request: &[u8],
) -> Vec<Vec<u8>> {
    if from.ip() != receiver {
        return Vec::new();
    }
    let (Some((first, count)), Some(&(oldest, _))) =
        (rtp::resend_request(request), backlog.front())
    else {
        return Vec::new();
    };
    // Where the request starts, from the oldest kept: past the backlog's
    // end when it starts before it, as sequence numbers wrap around.
    let start = usize::from(first.wrapping_sub(oldest));
    let end = start + usize::from(count);
    // What it asks for from there, then what it wraps around to.
    let wrapped = end.saturating_sub(1 << 16);
    (start..end.min(backlog.len()))
        .chain(0..wrapped.min(backlog.len()))
        .filter_map(|at| backlog.get(at))
        // Nothing it didn't ask for, should the backlog ever skip one.
        .filter(|(seq, _)| seq.wrapping_sub(first) < count)
        .map(|(_, packet)| rtp::resend(packet))
        .collect()
}

/// A property list's integer: one past `i64` as the `i64` of its bits, as
/// receivers read 64-bit integers.
fn int(n: u64) -> Value {
    Value::Integer((n as i64).into())
}

/// Set up a stream in `format` on `control` in realtime, after the
/// session, in AirPlay 2, or the ANNOUNCE, in AirPlay 1. Gives where its
/// packets go, and the speaker's own delay where it says.
fn realtime(
    control: &mut Control,
    encryption: &Encryption,
    sender: &Sender,
    format: Format,
) -> std::result::Result<(Transport, u32), Attempt> {
    let local = control.connection().local;
    let control_socket = UdpSocket::bind((local, 0))?;
    let control_port = control_socket.local_addr()?.port();
    let (data_port, receiver_control_port, output_latency) = match encryption {
        Encryption::Sealed(key) => {
            control.setup(sender)?;
            let stream =
                setup_stream(control, control_port, *key, format, false).map_err(turned_down)?;
            (port(&stream, "dataPort")?, port(&stream, "controlPort")?, 0)
        }
        _ => {
            let ports = announce_and_setup(control, control_port, encryption, format)
                .map_err(turned_down)?;
            control.keep_alive(|| Request::rtsp("OPTIONS", "*"))?;
            ports
        }
    };
    let remote = control.remote.ip();
    let data = UdpSocket::bind((local, 0))?;
    data.connect((remote, data_port))?;

    let transport = Transport::Realtime {
        data,
        control_socket,
        receiver_control: SocketAddr::new(remote, receiver_control_port),
        since_sync: 0,
        backlog: VecDeque::new(),
    };
    Ok((transport, output_latency))
}

/// Set up a buffered stream in `format` on `control`, timed by the
/// speaker's PTP clock: the session timed so, the speaker told we follow
/// it, and its clock heard, before the stream's SETUP. Turned down, or
/// its clock silent, it's refused, so the format goes in realtime next.
fn buffered(
    control: &mut Control,
    sender: &Sender,
    key: [u8; 32],
    format: Format,
    timing: &Timing,
) -> std::result::Result<Transport, Attempt> {
    let refused = |err: std::io::Error| Attempt::Refused(err.into());
    let local = control.connection().local;
    let remote = control.remote.ip();
    let following = timing.ptp.follow(remote);
    control.setup_by_ptp(sender).map_err(turned_down)?;
    let told = control.clock().now();
    control
        .set_peers(&[remote, local], timing.extended)
        .map_err(turned_down)?;
    let master = following
        .master_within(told, MASTER_WAIT)
        .ok_or_else(|| Attempt::Refused(Error::protocol("its PTP clock said nothing")))?;
    log::debug!("airplay: {remote} keeps PTP clock {:016X}", master.id);
    let control_socket = UdpSocket::bind((local, 0))?;
    let control_port = control_socket.local_addr()?.port();
    let stream = setup_stream(control, control_port, key, format, true).map_err(turned_down)?;
    if let Some(size) = unsigned(stream.get("audioBufferSize")) {
        log::debug!("airplay: {remote} buffers {size} bytes");
    }
    let at = SocketAddr::new(remote, port(&stream, "dataPort")?);
    let data = TcpStream::connect_timeout(&at, DATA_CONNECT).map_err(refused)?;
    data.set_nodelay(true).map_err(refused)?;
    data.set_write_timeout(Some(DATA_LOOK)).map_err(refused)?;
    Ok(Transport::Buffered {
        data,
        following,
        _control_socket: control_socket,
    })
}

/// Write all of `bytes` to `data`, whose writes wait `DATA_LOOK` each; given
/// up once it waits and `up` says so.
fn write_unless(
    data: &mut impl Write,
    mut bytes: &[u8],
    mut up: impl FnMut() -> bool,
) -> std::io::Result<()> {
    while !bytes.is_empty() {
        match data.write(bytes) {
            Ok(0) => return Err(ErrorKind::WriteZero.into()),
            Ok(written) => bytes = &bytes[written..],
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            // Which of the two it is depends on the system.
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if up() {
                    let why = "the speaker takes no more sound";
                    return Err(std::io::Error::new(ErrorKind::TimedOut, why));
                }
            }
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

/// How long `n` frames play for, at `rate` frames a second. Whole seconds
/// are counted apart: the frames of five days, times the nanoseconds of a
/// second, are more than 64 bits hold.
pub(crate) fn frames(n: u64, rate: u32) -> Duration {
    let (seconds, rest) = (n / u64::from(rate), n % u64::from(rate));
    Duration::from_secs(seconds) + Duration::from_nanos(rest * 1_000_000_000 / u64::from(rate))
}

/// AirPlay 2's second SETUP: the stream, in `format`, with the key its
/// packets are sealed with; buffered, or in realtime with the latencies
/// it may take. Gives the stream the receiver answers with.
fn setup_stream(
    control: &Control,
    control_port: u16,
    key: [u8; 32],
    format: Format,
    buffered: bool,
) -> Result<Dictionary> {
    let rate = u64::from(format.rate());
    let mut stream = Dictionary::new();
    stream.insert("audioFormat".into(), int(format.audio_format()));
    stream.insert("audioMode".into(), "default".into());
    stream.insert("controlPort".into(), int(control_port.into()));
    stream.insert("ct".into(), int(format.compression_type()));
    stream.insert("isMedia".into(), true.into());
    if !buffered {
        // From a quarter of a second to two.
        stream.insert("latencyMax".into(), int(rate * 2));
        stream.insert("latencyMin".into(), int(rate / 4));
    }
    stream.insert("shk".into(), Value::Data(key.to_vec()));
    stream.insert("spf".into(), int(format.frames() as u64));
    stream.insert("sr".into(), int(rate));
    let kind = if buffered {
        BUFFERED_TYPE
    } else {
        REALTIME_TYPE
    };
    stream.insert("type".into(), int(kind));
    stream.insert("supportsDynamicStreamID".into(), false.into());
    stream.insert(
        "streamConnectionID".into(),
        int(control.connection().session.into()),
    );
    let mut body = Dictionary::new();
    body.insert(
        "streams".into(),
        Value::Array(vec![Value::Dictionary(stream)]),
    );
    let uri = control.uri();
    let answer = control
        .exchange(Request::rtsp("SETUP", uri).plist(Value::Dictionary(body)))?
        .dictionary()?;
    answer
        .get("streams")
        .and_then(Value::as_array)
        .and_then(|streams| streams.first())
        .and_then(Value::as_dictionary)
        .cloned()
        .ok_or_else(|| Error::protocol("a stream SETUP without the stream"))
}

/// The stream SETUP's types: realtime and buffered sound.
const REALTIME_TYPE: u64 = 0x60;
const BUFFERED_TYPE: u64 = 103;

/// The port a stream SETUP answers with as `key`.
fn port(stream: &Dictionary, key: &str) -> Result<u16> {
    unsigned(stream.get(key))
        .and_then(|port| u16::try_from(port).ok())
        .ok_or_else(|| Error::protocol(format!("a stream SETUP without {key}")))
}

/// The key a speaker at `address` unwraps the sound's key with: the
/// AirPort's, which they all hold, or, for a fake one here, its own.
fn speaker_key(address: SocketAddr) -> PublicKey {
    #[cfg(any(test, feature = "fake"))]
    if crate::fake::listens_at(address) {
        return crate::rsa::PrivateKey::fake().public().clone();
    }
    #[cfg(not(any(test, feature = "fake")))]
    let _ = address;
    PublicKey::airport()
}

/// AirPlay 1: ANNOUNCE the stream, in `format`, with the key it's
/// encrypted with if it is, then SETUP with our ports. Gives the
/// receiver's data and control ports, and its own latency.
fn announce_and_setup(
    control: &mut Control,
    control_port: u16,
    encryption: &Encryption,
    format: Format,
) -> Result<(u16, u16, u32)> {
    let (rtpmap, fmtp) = format
        .sdp()
        .ok_or_else(|| Error::protocol(format!("AirPlay 1 has no name for {format}")))?;
    // Nothing after the payload type where there's nothing to say.
    let fmtp = if fmtp.is_empty() {
        String::new()
    } else {
        format!(" {fmtp}")
    };
    let (local, remote, session) = {
        let connection = control.connection();
        (connection.local, connection.remote.ip(), connection.session)
    };
    let family = if local.is_ipv4() { "IP4" } else { "IP6" };
    let mut sdp = format!(
        "v=0\r\no=iTunes {session} 0 IN {family} {local}\r\ns=iTunes\r\nc=IN {family} {remote}\r\n\
         t=0 0\r\nm=audio 0 RTP/AVP 96\r\na=rtpmap:96 {rtpmap}\r\na=fmtp:96{fmtp}\r\n"
    );
    if let Encryption::Aes { key, iv } = encryption {
        let wrapped = speaker_key(control.remote).encrypt(key);
        sdp += &format!(
            "a=rsaaeskey:{}\r\na=aesiv:{}\r\n",
            crypto::base64(&wrapped),
            crypto::base64(iv)
        );
    }
    let uri = control.uri();
    control.exchange(
        Request::rtsp("ANNOUNCE", uri.clone()).body("application/sdp", sdp.into_bytes()),
    )?;
    let answer = control.exchange(Request::rtsp("SETUP", uri).header(
        "Transport",
        format!(
            "RTP/AVP/UDP;unicast;interleaved=0-1;mode=record;control_port={control_port};timing_port={}",
            control.timing_port
        ),
    ))?;
    if let Some(session) = answer.header("Session") {
        control.rtsp_session = Some(session.split(';').next().unwrap_or(session).to_owned());
    }
    let transport = answer.header("Transport").unwrap_or_default();
    let port = |key: &str| {
        transport
            .split(';')
            .filter_map(|part| part.split_once('='))
            .find(|(name, _)| *name == key)
            .and_then(|(_, port)| port.parse().ok())
            .ok_or_else(|| Error::protocol(format!("a SETUP without {key}")))
    };
    let latency = answer
        .header("Audio-Latency")
        .and_then(|frames| frames.parse().ok())
        .unwrap_or(0);
    Ok((port("server_port")?, port("control_port")?, latency))
}

#[cfg(test)]
#[path = "tests/audio_hooks.rs"]
mod hooks;

#[cfg(test)]
#[path = "tests/audio.rs"]
mod tests;
