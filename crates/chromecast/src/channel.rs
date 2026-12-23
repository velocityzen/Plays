//! The TLS connection to a device: Cast messages each way, read on one
//! thread while others write. Devices sign their own certificates, so any
//! is taken here, the handshake still checked against it, and handed on, to
//! say which device it is (`identity`). A write the device takes nothing
//! of for too long fails, which closes the connection: the system times
//! it, or in tests a thread of the channel's, by the clock it's given.

use std::fmt;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::str::FromStr;
use std::sync::{Arc, Mutex};
#[cfg(any(test, feature = "fake"))]
use std::thread;
use std::time::Duration;
#[cfg(any(test, feature = "fake"))]
use std::time::Instant;

use network::clock::Clock;
use network::http::Deadline;
use network::lock;
#[cfg(any(test, feature = "fake"))]
use network::sync::{Stop, Watched};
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
/// nothing for that long is gone. In tests, by the clock.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// What a device is known by, as SHA-256 has it: the key it proves it has,
/// or the certificate it shows. What poses as a device has its own.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Fingerprint(pub [u8; 32]);

impl Fingerprint {
    /// That of a key or a certificate, as DER.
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

/// What TLS has to send, as records.
fn sealed(tls: &mut Connection) -> io::Result<Vec<u8>> {
    let mut records = Vec::new();
    while tls.wants_write() {
        tls.write_tls(&mut records)?;
    }
    Ok(records)
}

/// Send what TLS has to, with `writing` held so records go in order, but
/// not the TLS lock, so the reading half needn't wait on a device slow to
/// take them.
fn flush(tls: &Mutex<Connection>, writing: &Mutex<Writing>, mut tcp: &TcpStream) -> io::Result<()> {
    let _writing = lock(writing);
    let records = sealed(&mut lock(tls))?;
    #[cfg(any(test, feature = "fake"))]
    let _watched = _writing.begin();
    tcp.write_all(&records)
}

/// What a write holds while records are sealed and sent, which keeps them
/// in order: nothing more, as the system times the writes.
#[cfg(not(any(test, feature = "fake")))]
type Writing = ();

/// What a write holds while records are sealed and sent, which keeps them
/// in order: in tests, the watch that times the writes.
#[cfg(any(test, feature = "fake"))]
type Writing = Arc<Watch>;

/// The writes to a device, which a thread of the channel's watches, and
/// the clock they're timed by: in tests, which step the clock, in the
/// system's place.
#[cfg(any(test, feature = "fake"))]
struct Watch {
    writes: Watched<Writes>,
    clock: Clock,
}

/// The write under way, if one is, and whether the connection is closed,
/// which ends the watch.
#[cfg(any(test, feature = "fake"))]
#[derive(Default)]
struct Writes {
    under_way: Option<Under>,
    closed: bool,
}

/// A write under way: since when, by the clock, and word once it's done.
#[cfg(any(test, feature = "fake"))]
#[derive(Clone)]
struct Under {
    since: Instant,
    done: Arc<Stop>,
}

/// A write being watched, till it's dropped.
#[cfg(any(test, feature = "fake"))]
struct Watching<'a> {
    watch: &'a Watch,
    done: Arc<Stop>,
}

#[cfg(any(test, feature = "fake"))]
impl Watch {
    /// Writes on `tcp` wait as long as a thread of the channel's lets
    /// them, which shuts it once one has waited `WRITE_TIMEOUT` by
    /// `clock`.
    fn start(tcp: &TcpStream, clock: &Clock) -> io::Result<Writing> {
        tcp.set_write_timeout(None)?;
        let shut = tcp.try_clone()?;
        let watch = Arc::new(Self::new(clock.clone()));
        let watching = Arc::clone(&watch);
        thread::Builder::new()
            .name("chromecast writes".into())
            .spawn(move || watching.run(&shut))?;
        Ok(watch)
    }

    fn new(clock: Clock) -> Self {
        Self {
            writes: Watched::default(),
            clock,
        }
    }

    /// Watch a write from now till what's given back is dropped.
    fn begin(&self) -> Watching<'_> {
        let since = self.clock.now();
        let done = Arc::new(Stop::default());
        self.writes.lock().under_way = Some(Under {
            since,
            done: Arc::clone(&done),
        });
        Watching { watch: self, done }
    }

    /// The connection is closed, so the watch is over.
    fn close(&self) {
        self.writes.lock().closed = true;
    }

    /// Shut `tcp` once a write has waited `WRITE_TIMEOUT` for the device to
    /// take it, which ends the write and the reading half; or end once the
    /// connection is closed.
    fn run(&self, tcp: &TcpStream) {
        loop {
            let under = {
                let writes = self
                    .writes
                    .wait_until(|writes| writes.closed || writes.under_way.is_some());
                match &writes.under_way {
                    Some(under) if !writes.closed => under.clone(),
                    _ => return,
                }
            };
            if self
                .clock
                .wait_until(under.since + WRITE_TIMEOUT, &under.done)
            {
                // Done in time.
                continue;
            }
            log::info!("chromecast: the device took nothing for {WRITE_TIMEOUT:?}");
            let _ = tcp.shutdown(Shutdown::Both);
            self.close();
            return;
        }
    }
}

#[cfg(any(test, feature = "fake"))]
impl Drop for Watching<'_> {
    /// The write is done: no longer under way, and the watch told so.
    fn drop(&mut self) {
        self.watch.writes.lock().under_way = None;
        self.done.stop();
        self.watch.clock.wake();
    }
}

/// Writes on `tcp` wait `WRITE_TIMEOUT` at most for the device to take
/// them, as the system times them.
#[cfg(not(any(test, feature = "fake")))]
fn time_writes(tcp: &TcpStream, _clock: &Clock) -> io::Result<Writing> {
    tcp.set_write_timeout(Some(WRITE_TIMEOUT))
}

/// Writes on `tcp` are timed by a thread of the channel's, by `clock`.
#[cfg(any(test, feature = "fake"))]
fn time_writes(tcp: &TcpStream, clock: &Clock) -> io::Result<Writing> {
    Watch::start(tcp, clock)
}

/// The writing half.
pub(crate) struct Channel {
    tls: Arc<Mutex<Connection>>,
    /// Held while records are sealed and sent, which keeps them in order.
    writing: Arc<Mutex<Writing>>,
    tcp: TcpStream,
    /// The watch on the writes, in tests, told once nothing more is
    /// written.
    #[cfg(any(test, feature = "fake"))]
    watch: Arc<Watch>,
    /// Sends held once sealed, as a device taking nothing holds them, while
    /// a test says.
    #[cfg(test)]
    held: Watched<Held>,
}

/// Whether a test holds sends once they're sealed, and how many wait.
#[cfg(test)]
#[derive(Default)]
struct Held {
    held: bool,
    waiting: usize,
}

/// The reading half, for one thread.
pub(crate) struct Incoming {
    tls: Arc<Mutex<Connection>>,
    writing: Arc<Mutex<Writing>>,
    tcp: Arc<TcpStream>,
    /// What's been read and not yet made into messages.
    plain: Vec<u8>,
    closed: bool,
}

impl Channel {
    /// Connect at the first of `addresses` that takes it, how long that
    /// takes read off `clock`: the system's, or as a test has it, one it
    /// steps, which times the writes after too. The certificate the device
    /// showed comes back with the connection.
    pub fn connect_timed_by(
        addresses: &[SocketAddr],
        clock: &Clock,
    ) -> Result<(Self, Incoming, CertificateDer<'static>)> {
        let (tcp, remote) = network::connect_first_by(
            addresses,
            CONNECT_TIMEOUT,
            clock,
            TcpStream::connect_timeout,
        )?;
        let name = ServerName::IpAddress(remote.ip().into());
        let tls = ClientConnection::new(client_config()?, name).map_err(io::Error::other)?;
        let (channel, incoming) = Self::start(tcp, tls.into(), clock)?;
        let shown = (lock(&channel.tls).peer_certificates())
            .and_then(|shown| shown.first().cloned())
            .ok_or_else(|| Error::protocol("no certificate shown"))?;
        Ok((channel, incoming, shown))
    }

    /// Shake hands on `tcp` as `tls` is to, client or server, within
    /// `HANDSHAKE_TIMEOUT` all told, read off `clock`, which in tests times
    /// the writes after it too.
    pub fn start(
        tcp: TcpStream,
        mut tls: Connection,
        clock: &Clock,
    ) -> io::Result<(Self, Incoming)> {
        tcp.set_nodelay(true)?;
        let mut shaking = Deadline::timed_by(&tcp, clock.clone());
        shaking.start(HANDSHAKE_TIMEOUT);
        while tls.is_handshaking() {
            tls.complete_io(&mut shaking)?;
        }
        // What came in the same read as the end of the handshake, which TLS
        // has taken in already: nothing more may come to read it with.
        let mut plain = Vec::new();
        let closed = match tls.reader().read_to_end(&mut plain) {
            Ok(_) => true,
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => false,
            Err(err) => return Err(err),
        };
        // Reads wait as long as it takes.
        tcp.set_read_timeout(None)?;
        let writing = Arc::new(Mutex::new(time_writes(&tcp, clock)?));
        let tls = Arc::new(Mutex::new(tls));
        let channel = Self {
            tls: Arc::clone(&tls),
            #[cfg(any(test, feature = "fake"))]
            watch: Arc::clone(&lock(&writing)),
            writing: Arc::clone(&writing),
            tcp: tcp.try_clone()?,
            #[cfg(test)]
            held: Watched::default(),
        };
        let incoming = Incoming {
            tls,
            writing,
            tcp: Arc::new(tcp),
            plain,
            closed,
        };
        Ok((channel, incoming))
    }

    /// Send a message; if the device won't take it in time, the
    /// connection is closed, which ends the reading half.
    pub fn send(&self, message: &CastMessage) -> io::Result<()> {
        self.send_frame(&message.frame())
    }

    /// Send a message as it's framed.
    pub(crate) fn send_frame(&self, frame: &[u8]) -> io::Result<()> {
        // Taken first, so the message is sealed and sent in its place, and
        // what's sent is said to have gone or not.
        let _writing = lock(&self.writing);
        let records = {
            let mut tls = lock(&self.tls);
            tls.writer().write_all(frame)?;
            sealed(&mut tls)?
        };
        #[cfg(any(test, feature = "fake"))]
        let watched = _writing.begin();
        #[cfg(test)]
        self.wait_while_held();
        let flushed = (&self.tcp).write_all(&records);
        #[cfg(any(test, feature = "fake"))]
        drop(watched);
        if flushed.is_err() {
            let _ = self.tcp.shutdown(Shutdown::Both);
        }
        flushed
    }

    /// Wait while a test holds sends, as a device taking nothing would.
    #[cfg(test)]
    fn wait_while_held(&self) {
        self.held.lock().waiting += 1;
        self.held.wait_until(|held| !held.held).waiting -= 1;
    }

    /// Say goodbye and close the connection, which ends the reading half.
    pub fn close(&self) {
        lock(&self.tls).send_close_notify();
        let _ = flush(&self.tls, &self.writing, &self.tcp);
        let _ = self.tcp.shutdown(Shutdown::Both);
        #[cfg(any(test, feature = "fake"))]
        self.watch.close();
    }
}

#[cfg(any(test, feature = "fake"))]
impl Drop for Channel {
    /// Nothing more is written, so the watch is over.
    fn drop(&mut self) {
        self.watch.close();
    }
}

impl Incoming {
    /// How long a read waits before `next` gives up with `WouldBlock` or
    /// `TimedOut`; it can be called again after. In tests, a thread of the
    /// session's keeps the heartbeat, and reads wait as long as it takes.
    #[cfg(not(any(test, feature = "fake")))]
    pub fn set_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.tcp.set_read_timeout(timeout)
    }

    /// The next message, waited for as long as it takes, or `None` once
    /// the other side has closed.
    pub fn next(&mut self) -> io::Result<Option<CastMessage>> {
        let tcp = Arc::clone(&self.tcp);
        self.next_read(&mut &*tcp)
    }

    /// The next message that `is` the one waited for, those before it
    /// passed over, or `None` once the other side has closed: `TimedOut` or
    /// `WouldBlock` where none is there `within` from now, read off `clock`.
    pub fn within(
        &mut self,
        within: Duration,
        clock: &Clock,
        is: impl Fn(&CastMessage) -> bool,
    ) -> io::Result<Option<CastMessage>> {
        let tcp = Arc::clone(&self.tcp);
        let mut timed = Deadline::timed_by(&*tcp, clock.clone());
        timed.start(within);
        let found = loop {
            match self.next_read(&mut timed) {
                Ok(Some(message)) if !is(&message) => {}
                Err(err) if err.kind() == io::ErrorKind::InvalidData => {}
                found => break found,
            }
        };
        // Reads wait as long as it takes again.
        tcp.set_read_timeout(None)?;
        found
    }

    /// The next message, as `next`, what comes read by `tcp`.
    fn next_read(&mut self, tcp: &mut impl Read) -> io::Result<Option<CastMessage>> {
        loop {
            if let Some(message) = proto::take(&mut self.plain)? {
                return Ok(Some(message));
            }
            if self.closed {
                return Ok(None);
            }
            let mut buffer = [0; 16 * 1024];
            // Read without the lock, so writing goes on meanwhile.
            let n = tcp.read(&mut buffer)?;
            if n == 0 {
                self.closed = true;
                continue;
            }
            let mut tls = lock(&self.tls);
            let mut rest = &buffer[..n];
            while !rest.is_empty() {
                // TLS takes no more once the other side has said goodbye, so
                // whatever came after that is dropped.
                if tls.read_tls(&mut rest)? == 0 {
                    self.closed = true;
                    break;
                }
                let state = tls.process_new_packets().map_err(io::Error::other)?;
                let ready = state.plaintext_bytes_to_read();
                if ready > 0 {
                    let start = self.plain.len();
                    self.plain.resize(start + ready, 0);
                    tls.reader().read_exact(&mut self.plain[start..])?;
                }
                if state.peer_has_closed() {
                    self.closed = true;
                    break;
                }
            }
            // What TLS answers itself, rarely anything, sent without the
            // lock, behind what's being written.
            let answers = tls.wants_write();
            drop(tls);
            if answers {
                flush(&self.tls, &self.writing, &self.tcp)?;
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/channel.rs"]
mod tests;
