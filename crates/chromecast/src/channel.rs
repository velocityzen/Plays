//! The encrypted connection to a device.
//!
//! One thread has the connection. It reads Cast messages, and sends those that
//! other threads give it. The connection accepts every certificate, because
//! each device signs its own. The handshake still proves that the device has
//! the matching key, and the certificate then identifies the device. A write
//! that takes too long closes the connection.

use std::collections::VecDeque;
use std::fmt;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::str::FromStr;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use network::clock::Clock;
use network::duplex::{Bell, Duplex};
use network::http::Deadline;
use rustls::client::Resumption;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, Connection, DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};

use crate::error::{Error, Result};
use crate::proto::{self, CastMessage};

/// How long each address has to take the connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// How long the whole handshake may take, however the device sends it.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a write waits for the device to take it: one that takes
/// nothing for that long is gone.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
/// How many messages wait to be sent before nothing more is read, as each
/// that's read may be answered.
const MAX_UNSENT: usize = 64;

pub(crate) fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// The SHA-256 hash that identifies a device.
///
/// It is the hash of the key that the device proved, or of its certificate if
/// it proved no key.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Fingerprint(pub [u8; 32]);

impl Fingerprint {
    /// Returns the fingerprint of a key or a certificate in DER format.
    pub fn of(der: &[u8]) -> Self {
        Self(Sha256::digest(der).into())
    }
}

/// As hex, as it's kept.
impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

/// As `Display` writes it, either case.
impl FromStr for Fingerprint {
    type Err = String;

    fn from_str(text: &str) -> std::result::Result<Self, String> {
        if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(format!("not a fingerprint: {text:?}"));
        }
        let digit = |byte: u8| (byte as char).to_digit(16).unwrap_or_default() as u8;
        let mut bytes = [0; 32];
        for (byte, pair) in bytes.iter_mut().zip(text.as_bytes().chunks(2)) {
            *byte = digit(pair[0]) << 4 | digit(pair[1]);
        }
        Ok(Self(bytes))
    }
}

/// Takes any certificate, as a device's is its own. The handshake's
/// signature is still checked against it.
#[derive(Debug)]
struct Any {
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Any {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            certificate,
            signed,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            certificate,
            signed,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// A connection's TLS, taking any certificate. Never resumed, so each
/// handshake shows one.
fn client_config() -> io::Result<Arc<ClientConfig>> {
    let provider = provider();
    let any = Arc::new(Any {
        provider: Arc::clone(&provider),
    });
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(any)
        .with_no_client_auth();
    config.resumption = Resumption::disabled();
    Ok(Arc::new(config))
}

/// The other end of a connection's sends: what's given to it is sent, in
/// order, by the thread that has the [`Channel`].
#[derive(Clone)]
pub(crate) struct Outgoing {
    given: mpsc::Sender<Given>,
    bell: Bell,
}

/// What a channel is given to do.
enum Given {
    /// Send a message, as it's framed.
    Frame(Vec<u8>),
    /// Say goodbye and close the connection.
    Close,
}

impl Outgoing {
    /// Give a message to send: an error once the connection is gone. The
    /// other side not taking it in time closes the connection.
    pub fn send(&self, message: &CastMessage) -> io::Result<()> {
        self.send_frame(message.frame())
    }

    /// Give a message to send as it's framed.
    pub(crate) fn send_frame(&self, frame: Vec<u8>) -> io::Result<()> {
        self.give(Given::Frame(frame))
    }

    /// Say goodbye and close the connection, once what was given before is
    /// sent, which ends the reading.
    pub fn close(&self) {
        let _ = self.give(Given::Close);
    }

    /// Have the thread look again at all it does.
    pub fn ring(&self) {
        self.bell.ring();
    }

    fn give(&self, given: Given) -> io::Result<()> {
        (self.given.send(given)).map_err(|_| io::Error::from(io::ErrorKind::NotConnected))?;
        self.bell.ring();
        Ok(())
    }
}

/// A connection, for one thread: it reads what the other side says, and
/// sends what [`Outgoing`] is given, while it's in here.
pub(crate) struct Channel {
    tls: Connection,
    tcp: Duplex,
    given: mpsc::Receiver<Given>,
    /// What was given and isn't sealed yet, as it waits for `sending`.
    unsent: VecDeque<Given>,
    sending: Option<Sending>,
    /// What's been read and not yet made into messages.
    plain: Vec<u8>,
    stage: Stage,
}

/// A message being sent, sealed.
struct Sending {
    /// What of it the other side has yet to take.
    records: Vec<u8>,
    /// Since when, by the clock.
    since: Instant,
}

/// How far a connection is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    Open,
    /// We said goodbye, which is sent yet. Nothing more is read.
    Leaving,
    /// Either side closed it. What was read before is still taken.
    Closed,
}

/// What came of waiting for a message.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Came {
    Message(CastMessage),
    /// None by the time it was waited for.
    Late,
    /// Either side closed the connection, so none will.
    Closed,
}

impl Channel {
    /// Connect at the first of `addresses` that takes it. All it waits for
    /// is timed by `clock`: the system's, or as a test has it, one it
    /// steps. The certificate the device showed comes back with the
    /// connection.
    pub fn connect_with_clock(
        addresses: &[SocketAddr],
        clock: &Clock,
    ) -> Result<(Outgoing, Self, CertificateDer<'static>)> {
        let (tcp, remote) = network::connect_first_with_clock(
            addresses,
            CONNECT_TIMEOUT,
            clock,
            TcpStream::connect_timeout,
        )?;
        let name = ServerName::IpAddress(remote.ip().into());
        let tls = ClientConnection::new(client_config()?, name).map_err(io::Error::other)?;
        let (outgoing, channel) = Self::start(tcp, tls.into(), clock)?;
        let shown = (channel.tls.peer_certificates())
            .and_then(|shown| shown.first().cloned())
            .ok_or_else(|| Error::protocol("no certificate shown"))?;
        Ok((outgoing, channel, shown))
    }

    /// Shake hands on `tcp` as `tls` is to, client or server, within
    /// `HANDSHAKE_TIMEOUT` all told, read off `clock`, which times what
    /// comes after it too.
    pub fn start(
        tcp: TcpStream,
        mut tls: Connection,
        clock: &Clock,
    ) -> io::Result<(Outgoing, Self)> {
        tcp.set_nodelay(true)?;
        let mut shaking = Deadline::with_clock(&tcp, clock.clone());
        shaking.start(HANDSHAKE_TIMEOUT);
        while tls.is_handshaking() {
            tls.complete_io(&mut shaking)?;
        }
        // What came in the same read as the end of the handshake, which TLS
        // has taken in already: nothing more may come to read it with.
        let mut plain = Vec::new();
        let stage = match tls.reader().read_to_end(&mut plain) {
            Ok(_) => Stage::Closed,
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => Stage::Open,
            Err(err) => return Err(err),
        };
        let tcp = Duplex::new(tcp, clock)?;
        let (giving, given) = mpsc::channel();
        let outgoing = Outgoing {
            given: giving,
            bell: tcp.bell(),
        };
        let channel = Self {
            tls,
            tcp,
            given,
            unsent: VecDeque::new(),
            sending: None,
            plain,
            stage,
        };
        Ok((outgoing, channel))
    }

    /// The clock that what it waits for is timed by.
    pub fn clock(&self) -> &Clock {
        self.tcp.clock()
    }

    /// The next message, waited for till `until`, or for as long as it
    /// takes, while what's given is sent. After an error of the kind
    /// `InvalidData`, for what's no message, the next can still be waited
    /// for; any other is the end of the connection.
    pub fn next(&mut self, until: Option<Instant>) -> io::Result<Came> {
        loop {
            if let Some(message) = proto::take(&mut self.plain)? {
                return Ok(Came::Message(message));
            }
            if self.stage != Stage::Closed {
                self.write()?;
            }
            if self.stage == Stage::Closed {
                return Ok(Came::Closed);
            }
            // One that takes nothing of what it's told is listened to no
            // more till it does, so what waits for it has an end.
            let listens = self.stage == Stage::Open && self.unsent.len() < MAX_UNSENT;
            if listens && self.read()? {
                continue;
            }
            if until.is_some_and(|until| self.clock().now() >= until) {
                return Ok(Came::Late);
            }
            self.wait(until)?;
        }
    }

    /// The next message that `is` the one waited for, those before it
    /// passed over: late where none is there `within` from now.
    pub fn within(
        &mut self,
        within: Duration,
        is: impl Fn(&CastMessage) -> bool,
    ) -> io::Result<Came> {
        let until = self.clock().now() + within;
        loop {
            match self.next(Some(until)) {
                Ok(Came::Message(message)) if !is(&message) => {}
                Err(err) if err.kind() == io::ErrorKind::InvalidData => {}
                came => return came,
            }
            if self.clock().now() >= until {
                return Ok(Came::Late);
            }
        }
    }

    /// Send what's given, reading nothing, till `until`, or till it's given
    /// more or its bell is rung: false once the connection is closed.
    pub fn pause(&mut self, until: Instant) -> io::Result<bool> {
        if self.stage != Stage::Closed {
            self.write()?;
        }
        if self.stage == Stage::Closed {
            return Ok(false);
        }
        self.wait(Some(until))?;
        Ok(true)
    }

    /// Say goodbye and close the connection, once what was given before is
    /// sent.
    pub fn close(mut self) {
        let closed = loop {
            self.unsent.extend(self.given.try_iter());
            if self.stage == Stage::Open {
                self.unsent.push_back(Given::Close);
            }
            match self.write() {
                Ok(()) if self.stage != Stage::Closed => {}
                closed => break closed,
            }
            if let Err(err) = self.wait(None) {
                break Err(err);
            }
        };
        if let Err(err) = closed {
            log::debug!("chromecast: closing the connection: {err}");
        }
    }

    /// Wait for the other side to say or take more, for the bell, or for
    /// `until`; or for as long as a write may take, if one is under way.
    fn wait(&mut self, until: Option<Instant>) -> io::Result<()> {
        let gives_up = (self.sending.as_ref()).map(|sending| sending.since + WRITE_TIMEOUT);
        self.tcp.wait(until.into_iter().chain(gives_up).min())
    }

    /// Send what's given, for as long as the other side takes it: `TimedOut`
    /// once it has taken nothing whole for as long as a write may wait.
    fn write(&mut self) -> io::Result<()> {
        self.unsent.extend(self.given.try_iter());
        loop {
            if let Some(sending) = &mut self.sending {
                match self.tcp.write(&sending.records) {
                    Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                    Ok(n) => {
                        sending.records.drain(..n);
                        if sending.records.is_empty() {
                            self.sending = None;
                        }
                    }
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                        if self.tcp.clock().now() < sending.since + WRITE_TIMEOUT {
                            return Ok(());
                        }
                        log::info!("chromecast: the device took nothing for {WRITE_TIMEOUT:?}");
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                    Err(err) => return Err(err),
                }
                continue;
            }
            if self.stage == Stage::Leaving {
                let _ = self.tcp.shutdown();
                self.stage = Stage::Closed;
                return Ok(());
            }
            match self.unsent.pop_front() {
                Some(Given::Frame(frame)) => {
                    let mut rest = frame.as_slice();
                    while !rest.is_empty() {
                        // As much as TLS holds at once.
                        let n = self.tls.writer().write(rest)?;
                        if n == 0 {
                            return Err(io::ErrorKind::WriteZero.into());
                        }
                        rest = &rest[n..];
                        self.seal()?;
                    }
                }
                Some(Given::Close) => {
                    self.tls.send_close_notify();
                    self.seal()?;
                    self.stage = Stage::Leaving;
                }
                None => return Ok(()),
            }
        }
    }

    /// Have what TLS has to send sent next, as records.
    fn seal(&mut self) -> io::Result<()> {
        if !self.tls.wants_write() {
            return Ok(());
        }
        let since = self.clock().now();
        let sending = self.sending.get_or_insert_with(|| Sending {
            records: Vec::new(),
            since,
        });
        while self.tls.wants_write() {
            self.tls.write_tls(&mut sending.records)?;
        }
        Ok(())
    }

    /// Read some of what the other side sent, if there's any: whether there
    /// was, or it closed the connection.
    fn read(&mut self) -> io::Result<bool> {
        let mut buffer = [0; 16 * 1024];
        let n = match self.tcp.read(&mut buffer) {
            Ok(n) => n,
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => return Ok(false),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => return Ok(true),
            Err(err) => return Err(err),
        };
        if n == 0 {
            self.stage = Stage::Closed;
        }
        let mut rest = &buffer[..n];
        while !rest.is_empty() {
            // TLS takes no more once the other side has said goodbye, so
            // whatever came after that is dropped.
            if self.tls.read_tls(&mut rest)? == 0 {
                self.stage = Stage::Closed;
                break;
            }
            let state = (self.tls.process_new_packets()).map_err(io::Error::other)?;
            let ready = state.plaintext_bytes_to_read();
            if ready > 0 {
                let start = self.plain.len();
                self.plain.resize(start + ready, 0);
                self.tls.reader().read_exact(&mut self.plain[start..])?;
            }
            if state.peer_has_closed() {
                self.stage = Stage::Closed;
                break;
            }
        }
        // What TLS answers itself, rarely anything, behind what's being
        // sent.
        self.seal()?;
        Ok(true)
    }
}

#[cfg(test)]
#[path = "tests/channel.rs"]
mod tests;
