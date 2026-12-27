//! The encrypted connection to a device.
//!
//! One thread reads Cast messages, and other threads can write. The connection
//! accepts every certificate, because each device signs its own. The handshake
//! still proves that the device has the matching key, and the certificate then
//! identifies the device. A write that takes too long fails and closes the
//! connection.

use std::fmt;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use std::time::Instant;

use network::clock::Clock;
use network::http::Deadline;
use network::lock;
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
/// nothing for that long is gone.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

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
    let writing = lock(writing);
    let records = sealed(&mut lock(tls))?;
    let _watched = writing.begin();
    tcp.write_all(&records)
}

/// What a write holds while records are sealed and sent, which keeps them
/// in order: the watch that times the writes.
type Writing = Arc<Watch>;

/// The writes to a device, which a thread of the channel's watches, and
/// the clock they're timed by.
struct Watch {
    writes: Watched<Writes>,
    clock: Clock,
}

/// The write under way, if one is, and whether the connection is closed,
/// which ends the watch.
#[derive(Default)]
struct Writes {
    under_way: Option<Under>,
    closed: bool,
}

/// A write under way: since when, by the clock, and word once it's done.
#[derive(Clone)]
struct Under {
    since: Instant,
    done: Arc<Stop>,
}

/// A write being watched, till it's dropped.
struct Watching<'a> {
    watch: &'a Watch,
    done: Arc<Stop>,
}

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

impl Drop for Watching<'_> {
    /// The write is done: no longer under way, and the watch told so.
    fn drop(&mut self) {
        self.watch.writes.lock().under_way = None;
        self.done.stop();
        self.watch.clock.wake();
    }
}

/// The writing half.
pub(crate) struct Channel {
    tls: Arc<Mutex<Connection>>,
    /// Held while records are sealed and sent, which keeps them in order.
    writing: Arc<Mutex<Writing>>,
    tcp: TcpStream,
    /// The watch on the writes, told once nothing more is written.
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
    /// steps. It times the writes after too. The certificate the device
    /// showed comes back with the connection.
    pub fn connect_with_clock(
        addresses: &[SocketAddr],
        clock: &Clock,
    ) -> Result<(Self, Incoming, CertificateDer<'static>)> {
        let (tcp, remote) = network::connect_first_with_clock(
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
    /// `HANDSHAKE_TIMEOUT` all told, read off `clock`, which times the
    /// writes after it too.
    pub fn start(
        tcp: TcpStream,
        mut tls: Connection,
        clock: &Clock,
    ) -> io::Result<(Self, Incoming)> {
        tcp.set_nodelay(true)?;
        let mut shaking = Deadline::with_clock(&tcp, clock.clone());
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
        let writing = Arc::new(Mutex::new(Watch::start(&tcp, clock)?));
        let tls = Arc::new(Mutex::new(tls));
        let channel = Self {
            tls: Arc::clone(&tls),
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
        let writing = lock(&self.writing);
        let records = {
            let mut tls = lock(&self.tls);
            tls.writer().write_all(frame)?;
            sealed(&mut tls)?
        };
        let watched = writing.begin();
        #[cfg(test)]
        self.wait_while_held();
        let flushed = (&self.tcp).write_all(&records);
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
        self.watch.close();
    }
}

impl Drop for Channel {
    /// Nothing more is written, so the watch is over.
    fn drop(&mut self) {
        self.watch.close();
    }
}

impl Incoming {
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
        let mut timed = Deadline::with_clock(&*tcp, clock.clone());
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
