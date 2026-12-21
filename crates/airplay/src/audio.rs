//! Live sound to a speaker, in the best format it lists that it takes
//! (`Format::ALL`) and Plays can code, sent as it is due on the stream's
//! clock, so the writer keeps time with the speaker. A format the speaker
//! turns down, Plays connects again with the next one down. AirPlay 2 speakers take it as
//! realtime audio, each packet sealed with a key sent in SETUP; AirPlay 1
//! ones as RAOP: plain, or, to a speaker that takes it only encrypted, in
//! AES under a key the ANNOUNCE gives wrapped for it.

use std::collections::VecDeque;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use network::clock::Clock;
use network::events::Receiver;
use network::lock;
use plist::{Dictionary, Value};

use crate::codec::{Encoder, Encoders, Format};
use crate::connection::Request;
use crate::crypto;
use crate::device::Device;
use crate::error::{Error, Result};
use crate::pairing::Credentials;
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
/// The lowest volume in dB, and silence.
const MIN_DB: f32 = -30.0;
const MUTED_DB: f32 = -144.0;

/// Packets sent, by sequence number: one after another, the oldest first.
type Backlog = Arc<Mutex<VecDeque<(u16, Vec<u8>)>>>;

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

/// The volume as AirPlay says it: dB from -30 to 0, or -144 for silence.
pub fn volume_db(volume: f32, muted: bool) -> f32 {
    if muted || volume <= 0.0 {
        MUTED_DB
    } else {
        MIN_DB - MIN_DB * volume.min(1.0)
    }
}

/// The volume, 0 to 1, from dB.
pub fn volume_from_db(db: f32) -> f32 {
    if db < MIN_DB {
        0.0
    } else {
        (1.0 - db / MIN_DB).min(1.0)
    }
}

pub struct AudioStream {
    control: Control,
    /// Where the packets go.
    data: UdpSocket,
    /// Ours, for sync packets out and resend requests in.
    control_socket: Arc<UdpSocket>,
    receiver_control: SocketAddr,
    encryption: Encryption,
    format: Format,
    /// What codes it, if the crate doesn't.
    encoder: Option<Box<dyn Encoder>>,
    ssrc: u32,
    seq: u16,
    /// RTP time of the next frame.
    timestamp: u32,
    /// Packets sealed, for their nonces.
    sealed: u64,
    /// Samples short of a packet.
    pending: Vec<f32>,
    /// When the stream started, on its clock and on NTP's, and the frames
    /// sent since.
    started: Option<(Instant, u64)>,
    sent: u64,
    since_sync: u64,
    /// The speaker's own delay, when it says.
    output_latency: u32,
    backlog: Backlog,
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
fn starting_at<T>(listed: Vec<(Format, T)>, start: Option<Format>) -> Vec<(Format, T)> {
    let rank = |format: &Format| Format::ALL.iter().position(|known| known == format);
    let Some(start) = start.as_ref().and_then(rank) else {
        return listed;
    };
    if listed.iter().any(|(format, _)| rank(format) >= Some(start)) {
        listed
            .into_iter()
            .filter(|(format, _)| rank(format) >= Some(start))
            .collect()
    } else {
        listed
    }
}

/// `listed`, each with what codes it if the crate doesn't: those
/// `encoders` has nothing for left out.
fn coded(listed: Vec<Format>, encoders: Encoders<'_>) -> Vec<(Format, Option<Box<dyn Encoder>>)> {
    listed
        .into_iter()
        .filter_map(|format| {
            if format.coded_here() {
                return Some((format, None));
            }
            let encoder = encoders(format);
            if encoder.is_none() {
                log::debug!("airplay: nothing here codes {format}");
            }
            Some((format, Some(encoder?)))
        })
        .collect()
}

/// The formats a speaker lists in `GET /info` for realtime sound, if it
/// says: none if it doesn't answer, or lists none Plays sends.
fn listed_by(control: &Control) -> Option<Vec<Format>> {
    let info = control
        .exchange(Request::rtsp("GET", "/info"))
        .and_then(|answer| answer.dictionary())
        .inspect_err(|err| log::debug!("airplay: a speaker didn't say its formats: {err}"))
        .ok()?;
    Format::listed_in(&info).filter(|listed| !listed.is_empty())
}

impl AudioStream {
    /// Connect to `device` and set up a stream, in the best format it
    /// takes that the crate codes; sound goes once written.
    pub fn connect(
        device: &Device,
        credentials: Option<&Credentials>,
        sender: &Sender,
    ) -> Result<(Self, Receiver<Event>)> {
        Self::timed_by(
            device,
            credentials,
            sender,
            None,
            &|_| None,
            Clock::system(),
        )
    }

    /// As `connect`, trying the formats from `start` down, as it played in
    /// before (the best it lists if none is that far down), and those
    /// `encoders` code besides.
    pub fn connect_from(
        device: &Device,
        credentials: Option<&Credentials>,
        sender: &Sender,
        start: Option<Format>,
        encoders: Encoders<'_>,
    ) -> Result<(Self, Receiver<Event>)> {
        Self::timed_by(
            device,
            credentials,
            sender,
            start,
            encoders,
            Clock::system(),
        )
    }

    /// As `connect_from`, the stream going by `clock`: when each packet is
    /// due, and how long the receiver has to answer.
    #[cfg(any(test, feature = "fake"))]
    pub fn connect_by(
        device: &Device,
        credentials: Option<&Credentials>,
        sender: &Sender,
        start: Option<Format>,
        encoders: Encoders<'_>,
        clock: Clock,
    ) -> Result<(Self, Receiver<Event>)> {
        Self::timed_by(device, credentials, sender, start, encoders, clock)
    }

    /// The formats it lists that are coded here or by `encoders`, the best
    /// first, from `start` down: tried in turn, each on a connection of its
    /// own, till one is taken. Only a refusal of the format goes on to the
    /// next.
    fn timed_by(
        device: &Device,
        credentials: Option<&Credentials>,
        sender: &Sender,
        start: Option<Format>,
        encoders: Encoders<'_>,
        clock: Clock,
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
        if !device.airplay2() && coded(by_codecs.clone(), encoders).is_empty() {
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
        let mut connected = Some(Control::connect(device, credentials, clock.clone())?);
        let listed = match &connected {
            Some((control, _)) if device.airplay2() => listed_by(control).unwrap_or(by_codecs),
            _ => by_codecs,
        };
        let listed = coded(listed, encoders);
        if listed.is_empty() {
            return Err(neither());
        }
        let mut refused = None;
        for (format, encoder) in starting_at(listed, start) {
            let (control, events) = match connected.take() {
                Some(connected) => connected,
                None => Control::connect(device, credentials, clock.clone())?,
            };
            match Self::open(control, encryption.clone(), sender, format, encoder) {
                Ok(stream) => return Ok((stream, events)),
                Err(Attempt::Refused(err)) => {
                    log::info!("airplay: {} turned down {format}: {err}", device.name);
                    refused = Some(err);
                }
                Err(Attempt::Failed(err)) => return Err(err),
            }
        }
        Err(refused.unwrap_or_else(neither))
    }

    /// Set up a stream in `format` on `control`, coded by `encoder` if the
    /// crate doesn't, and start it.
    fn open(
        mut control: Control,
        encryption: Encryption,
        sender: &Sender,
        format: Format,
        encoder: Option<Box<dyn Encoder>>,
    ) -> std::result::Result<Self, Attempt> {
        let local = control.connection().local;
        let control_socket = Arc::new(UdpSocket::bind((local, 0))?);
        let control_port = control_socket.local_addr()?.port();
        let (data_port, receiver_control_port, output_latency) = match &encryption {
            Encryption::Sealed(key) => {
                control.setup(sender)?;
                setup_stream(&control, control_port, *key, format).map_err(turned_down)?
            }
            _ => {
                let ports = announce_and_setup(&mut control, control_port, &encryption, format)
                    .map_err(turned_down)?;
                control.keep_alive(|| Request::rtsp("OPTIONS", "*"))?;
                ports
            }
        };
        let remote = control.remote.ip();
        let data = UdpSocket::bind((local, 0))?;
        data.connect((remote, data_port))?;

        let backlog = Backlog::default();
        let resends = Arc::clone(&control_socket);
        let kept = Arc::clone(&backlog);
        control.spawn("airplay resends", move |stop| {
            let _ = resends.set_read_timeout(Some(Duration::from_millis(100)));
            let mut buffer = [0; 64];
            while !stop.stopped() {
                let Ok((n, from)) = resends.recv_from(&mut buffer) else {
                    continue;
                };
                // Copied out, so the lock isn't held while they're sent.
                let packets = resends_for(&lock(&kept), remote, from, &buffer[..n]);
                for packet in packets {
                    let _ = resends.send_to(&packet, from);
                }
            }
        })?;

        let seq = rand::random();
        let mut stream = Self {
            control,
            data,
            control_socket,
            receiver_control: SocketAddr::new(remote, receiver_control_port),
            encryption,
            format,
            encoder,
            ssrc: rand::random(),
            seq,
            timestamp: latency(format.rate()),
            sealed: 0,
            pending: Vec::new(),
            started: None,
            sent: 0,
            since_sync: 0,
            output_latency,
            backlog,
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

    /// The format its sound goes in.
    pub fn format(&self) -> Format {
        self.format
    }

    /// The clock the stream goes by.
    #[cfg(any(test, feature = "fake"))]
    pub fn clock(&self) -> &Clock {
        self.control.clock()
    }

    /// How long after it's written a frame is heard: the speaker's
    /// buffer, its own delay, and the encoder's.
    pub fn latency(&self) -> Duration {
        let rate = self.format.rate();
        let delay = self.encoder.as_ref().map_or(0, |encoder| encoder.delay());
        frames(u64::from(latency(rate) + self.output_latency + delay), rate)
    }

    /// Frames written since the stream started, or since the last flush.
    pub fn frames(&self) -> u64 {
        self.sent + (self.pending.len() / CHANNELS) as u64
    }

    /// When the `frame`th frame since the stream started (or the last
    /// flush) is heard, on its clock; `None` before anything is sent.
    pub fn heard_at(&self, frame: u64) -> Option<Instant> {
        let (started, _) = self.started?;
        Some(started + frames(frame, self.format.rate()) + self.latency())
    }

    /// Send interleaved stereo samples, from -1 to 1, at the format's rate;
    /// louder ones go at full. Waits until each packet is due on the
    /// stream's clock, so the caller keeps time with the speaker: the first
    /// at once, each after it a packet's time later.
    pub fn write(&mut self, samples: &[f32]) -> Result<()> {
        self.pending.extend_from_slice(samples);
        let packet = self.format.frames() * CHANNELS;
        while self.pending.len() >= packet {
            let samples: Vec<f32> = self.pending.drain(..packet).collect();
            self.send(&samples)?;
        }
        Ok(())
    }

    fn send(&mut self, samples: &[f32]) -> Result<()> {
        let first = self.started.is_none();
        let rate = self.format.rate();
        let clock = self.control.clock();
        let (started, started_ntp) = *self
            .started
            .get_or_insert_with(|| (clock.now(), rtp::ntp_now()));
        clock.sleep_until(started + frames(self.sent, rate));
        if first || self.since_sync >= u64::from(rate) {
            let sync = rtp::sync(
                first,
                self.timestamp,
                latency(rate),
                rtp::ntp_after(started_ntp, self.sent, rate),
            );
            self.control_socket.send_to(&sync, self.receiver_control)?;
            self.since_sync = 0;
        }
        let header = rtp::audio_header(first, self.seq, self.timestamp, self.ssrc);
        let channelled = self.format.channelled(samples);
        let mut payload = match &mut self.encoder {
            Some(encoder) => encoder
                .encode(&channelled)
                .map_err(|why| Error::protocol(format!("coding {}: {why}", self.format)))?,
            None => self.format.encode(&channelled),
        };
        let mut packet = header.to_vec();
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
        self.data.send(&packet)?;
        let mut backlog = lock(&self.backlog);
        if backlog.len() == BACKLOG {
            backlog.pop_front();
        }
        backlog.push_back((self.seq, packet));
        drop(backlog);

        let n = (samples.len() / CHANNELS) as u64;
        self.seq = self.seq.wrapping_add(1);
        self.timestamp = self.timestamp.wrapping_add(n as u32);
        self.sent += n;
        self.since_sync += n;
        Ok(())
    }

    /// Drop what the speaker has yet to play, and what's short of a
    /// packet: for a pause or a seek. The next write starts afresh.
    pub fn flush(&mut self) -> Result<()> {
        self.pending.clear();
        let uri = self.control.uri();
        self.control.exchange(
            Request::rtsp("FLUSH", uri)
                .header("Range", "npt=0-")
                .header("RTP-Info", self.rtp_info()),
        )?;
        self.started = None;
        self.sent = 0;
        Ok(())
    }

    /// The speaker's volume, 0 to 1, or silent.
    pub fn set_volume(&mut self, volume: f32, muted: bool) -> Result<()> {
        let uri = self.control.uri();
        self.control.exchange(
            Request::rtsp("SET_PARAMETER", uri)
                .parameters(format!("volume: {:.6}\r\n", volume_db(volume, muted))),
        )?;
        Ok(())
    }

    /// The speaker's volume, 0 to 1, as it says.
    pub fn volume(&mut self) -> Result<f32> {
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

    /// End the stream.
    pub fn stop(self) {
        self.control.stop();
    }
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

/// How long `n` frames play for, at `rate` frames a second.
pub(crate) fn frames(n: u64, rate: u32) -> Duration {
    Duration::from_nanos(n * 1_000_000_000 / u64::from(rate))
}

/// AirPlay 2's second SETUP: the stream, in `format`, with the key its
/// packets are sealed with. Gives the receiver's data and control ports.
fn setup_stream(
    control: &Control,
    control_port: u16,
    key: [u8; 32],
    format: Format,
) -> Result<(u16, u16, u32)> {
    let int = |n: u64| Value::Integer(n.into());
    let rate = u64::from(format.rate());
    let mut stream = Dictionary::new();
    stream.insert("audioFormat".into(), int(format.audio_format()));
    stream.insert("audioMode".into(), "default".into());
    stream.insert("controlPort".into(), int(control_port.into()));
    stream.insert("ct".into(), int(format.compression_type()));
    stream.insert("isMedia".into(), true.into());
    // From a quarter of a second to two.
    stream.insert("latencyMax".into(), int(rate * 2));
    stream.insert("latencyMin".into(), int(rate / 4));
    stream.insert("shk".into(), Value::Data(key.to_vec()));
    stream.insert("spf".into(), int(format.frames() as u64));
    stream.insert("sr".into(), int(rate));
    stream.insert("type".into(), int(0x60));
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
    let stream = answer
        .get("streams")
        .and_then(Value::as_array)
        .and_then(|streams| streams.first())
        .and_then(Value::as_dictionary)
        .ok_or_else(|| Error::protocol("a stream SETUP without the stream"))?;
    let port = |key: &str| {
        unsigned(stream.get(key))
            .and_then(|port| u16::try_from(port).ok())
            .ok_or_else(|| Error::protocol(format!("a stream SETUP without {key}")))
    };
    Ok((port("dataPort")?, port("controlPort")?, 0))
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
#[path = "tests/audio.rs"]
mod tests;
