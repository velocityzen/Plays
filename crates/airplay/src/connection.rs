//! The control connection to a receiver.
//!
//! It carries RTSP and HTTP requests over one TCP connection, and is encrypted
//! after pairing. If a receiver asks for a code or a password with HTTP
//! Digest, the connection answers once.

use std::io::{Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream};
use std::time::Duration;

use network::clock::Clock;
use network::http::{Deadline, ReadTimeout, WriteTimeout};

use crate::channel::{self, Keys, Sealed};
use crate::credentials::{Credentials, TRANSIENT_PIN};
use crate::digest::Challenge;
use crate::error::{Error, Result};
use crate::message::{Message, Reader};
use pairing::{Paired, Setup, Verify};

/// How long each address has to take the connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// How long a receiver has to answer a request.
pub(crate) const REPLY_TIMEOUT: Duration = Duration::from_secs(10);
const USER_AGENT: &str = "AirPlay/550.10";

/// A connection, plain or encrypted: over TCP, but in tests. Reads from
/// and writes to its stream end by the deadline last started, which is
/// under the encryption: a frame is read as one, and each byte of it
/// isn't to have all the time left afresh.
pub(crate) enum Link<S = TcpStream> {
    Plain(Deadline<S>),
    Sealed(Sealed<Deadline<S>>),
}

impl Link {
    /// Creates a stream over `stream`, which measures its deadlines with
    /// `clock`.
    ///
    /// Until a deadline starts, a read uses the timeout of `stream`.
    pub fn with_clock(stream: TcpStream, clock: Clock) -> Self {
        Self::Plain(Deadline::with_clock(stream, clock))
    }

    fn tcp(&self) -> &TcpStream {
        match self {
            Self::Plain(stream) => stream.get_ref(),
            Self::Sealed(sealed) => sealed.get_ref().get_ref(),
        }
    }
}

impl<S> Link<S> {
    /// What's read from now on is to come `within` from now.
    fn deadline(&mut self, within: Duration) {
        match self {
            Self::Plain(stream) => stream.start(within),
            Self::Sealed(sealed) => sealed.get_mut().start(within),
        }
    }
}

impl<S: Read + ReadTimeout> Read for Link<S> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(buf),
            Self::Sealed(sealed) => sealed.read(buf),
        }
    }
}

impl<S: Write + WriteTimeout> Write for Link<S> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.write(buf),
            Self::Sealed(sealed) => sealed.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Plain(stream) => stream.flush(),
            Self::Sealed(sealed) => sealed.flush(),
        }
    }
}

/// A request to send.
pub(crate) struct Request {
    method: String,
    uri: String,
    version: &'static str,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    /// Creates an RTSP request.
    pub fn rtsp(method: &str, uri: impl Into<String>) -> Self {
        Self::new(method, uri, "RTSP/1.0")
    }

    /// Creates an HTTP request.
    pub fn http(method: &str, uri: impl Into<String>) -> Self {
        Self::new(method, uri, "HTTP/1.1")
    }

    fn new(method: &str, uri: impl Into<String>, version: &'static str) -> Self {
        Self {
            method: method.to_owned(),
            uri: uri.into(),
            version,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    /// Adds a header.
    pub fn header(mut self, name: &str, value: impl ToString) -> Self {
        self.headers.push((name.to_owned(), value.to_string()));
        self
    }

    /// Sets the body and its content type.
    pub fn body(self, content_type: &str, body: Vec<u8>) -> Self {
        let mut request = self.header("Content-Type", content_type);
        request.body = body;
        request
    }

    /// Sets the body to a binary property list.
    pub fn plist(self, value: plist::Value) -> Self {
        let mut body = Vec::new();
        plist::to_writer_binary(&mut body, &value).expect("a property list writes");
        self.body("application/x-apple-binary-plist", body)
    }

    /// Sets the body to lines with the format `name: value`, as SET_PARAMETER
    /// expects.
    pub fn parameters(self, text: String) -> Self {
        self.body("text/parameters", text.into_bytes())
    }

    /// What it is, for errors.
    fn describe(&self) -> String {
        format!("{} {}", self.method, self.uri)
    }
}

/// A receiver's answer.
pub(crate) type Response = Message;

impl Message {
    /// Returns the status code.
    pub fn status(&self) -> u16 {
        self.words().1.parse().unwrap_or(0)
    }

    /// Reads the body as a property list with a dictionary. The limits of
    /// [`crate::property_list`] apply.
    pub fn dictionary(&self) -> Result<plist::Dictionary> {
        crate::property_list::dictionary(&self.body)
            .ok_or_else(|| Error::protocol("an answer that isn't a property list"))
    }
}

pub(crate) struct Connection {
    /// Gone once a request fails on it.
    link: Option<Link>,
    reader: Reader,
    cseq: u32,
    /// Our address on the network the receiver is on.
    pub local: IpAddr,
    pub remote: SocketAddr,
    /// The RTSP session's number.
    pub session: u32,
    /// Who we are to the receiver, should it talk back.
    dacp_id: String,
    active_remote: u32,
    /// What a receiver asking by HTTP Digest is given: the code it showed
    /// when paired with, or its password.
    pub digest: Option<String>,
    /// Whether it has a password, which it asks for, not the code it
    /// shows.
    pub has_password: bool,
}

impl Connection {
    /// Connects to the first of the `addresses` that accepts a connection.
    pub fn open(addresses: &[SocketAddr]) -> Result<Self> {
        Self::open_with_clock(addresses, Clock::system())
    }

    /// Connects in the same way as [`open`](Self::open), but measures the time
    /// limits with `clock`.
    pub fn open_with_clock(addresses: &[SocketAddr], clock: Clock) -> Result<Self> {
        let (stream, remote) = network::connect_first_with_clock(
            addresses,
            CONNECT_TIMEOUT,
            &clock,
            TcpStream::connect_timeout,
        )?;
        stream.set_nodelay(true)?;
        Ok(Self {
            local: stream.local_addr()?.ip(),
            link: Some(Link::with_clock(stream, clock)),
            reader: Reader::default(),
            cseq: 0,
            remote,
            session: rand::random(),
            dacp_id: format!("{:016X}", rand::random::<u64>()),
            active_remote: rand::random(),
            digest: None,
            has_password: false,
        })
    }

    /// Adds the id of the remote control and the token of this stream to all
    /// later requests. The receiver uses them to send commands back.
    pub fn answer_to(&mut self, dacp_id: String, active_remote: u32) {
        self.dacp_id = dacp_id;
        self.active_remote = active_remote;
    }

    /// Returns the TCP connection, or `None` if it is closed.
    pub fn tcp(&self) -> Option<&TcpStream> {
        self.link.as_ref().map(Link::tcp)
    }

    /// Let the link go, and shut the connection, which the session may
    /// hold a clone of, so the receiver sees it go too.
    fn close(&mut self) {
        if let Some(link) = self.link.take() {
            let _ = link.tcp().shutdown(Shutdown::Both);
        }
    }

    /// Encrypts all later messages with `keys`.
    pub fn seal(&mut self, keys: Keys) {
        self.link = match self.link.take() {
            Some(Link::Plain(stream)) => Some(Link::Sealed(Sealed::new(stream, keys))),
            sealed => sealed,
        };
    }

    /// Returns the RTSP URI of the session.
    pub fn uri(&self) -> String {
        format!("rtsp://{}/{}", self.local, self.session)
    }

    /// Sends `request` and waits for its answer, which can have any status.
    ///
    /// If the request fails, or if the answer belongs to another request, the
    /// connection closes. This prevents that a late answer is read as the
    /// answer to the next request. All later requests then fail immediately.
    pub fn send(&mut self, request: &Request) -> Result<Response> {
        let Some(link) = self.link.as_mut() else {
            return Err(std::io::Error::from(std::io::ErrorKind::NotConnected).into());
        };
        self.cseq += 1;
        let mut headers = vec![
            ("CSeq".to_owned(), self.cseq.to_string()),
            ("User-Agent".to_owned(), USER_AGENT.to_owned()),
            ("DACP-ID".to_owned(), self.dacp_id.clone()),
            ("Active-Remote".to_owned(), self.active_remote.to_string()),
            ("Client-Instance".to_owned(), self.dacp_id.clone()),
        ];
        headers.retain(|(name, _)| {
            !request
                .headers
                .iter()
                .any(|(theirs, _)| theirs.eq_ignore_ascii_case(name))
        });
        headers.extend(request.headers.iter().cloned());
        if !request.body.is_empty() {
            headers.push(("Content-Length".to_owned(), request.body.len().to_string()));
        }
        let message = Message {
            start: format!("{} {} {}", request.method, request.uri, request.version),
            headers,
            body: request.body.clone(),
        };
        log::trace!("airplay: {}", request.describe());
        let answered = round_trip(link, &mut self.reader, &message.encode());
        let cseq = self.cseq.to_string();
        let response = answered.and_then(|response| match response.header("CSeq") {
            Some(theirs) if theirs != cseq => Err(Error::protocol(format!(
                "the answer to request {theirs}, waiting for {cseq}'s"
            ))),
            _ => Ok(response),
        });
        if response.is_err() {
            self.close();
        }
        let response = response?;
        log::trace!("airplay: {} → {}", request.describe(), response.status());
        Ok(response)
    }

    /// Sends `request`, and returns an error if the status of the answer is
    /// not a success.
    ///
    /// If the receiver asks for its code or its password, this method sends
    /// the request again with the known one. If none is known, or if the
    /// receiver refuses it, the error says that a PIN or a password is needed.
    pub fn exchange(&mut self, request: Request) -> Result<Response> {
        let describe = request.describe();
        let mut response = self.send(&request)?;
        if let Some(challenge) = asks_for_code(&response) {
            let Some(digest) = &self.digest else {
                log::info!("airplay: {describe}: it asks for {}", self.asked_for());
                return Err(self.needs());
            };
            let answer = challenge.answer(&request.method, &request.uri, digest);
            response = self.send(&request.header("Authorization", answer))?;
            if asks_for_code(&response).is_some() {
                log::info!("airplay: {describe}: it refused {}", self.asked_for());
                return Err(self.needs());
            }
        }
        match response.status() {
            200..=299 => Ok(response),
            status => Err(Error::Status {
                request: describe,
                status,
            }),
        }
    }

    fn pairing(&mut self, path: &str, hkp: u8, body: Vec<u8>) -> Result<Vec<u8>> {
        let request = Request::http("POST", path)
            .header("X-Apple-HKP", hkp)
            .body("application/octet-stream", body);
        Ok(self.exchange(request).map_err(turned_away)?.body)
    }

    /// Pairs without credentials (transient pairing), and encrypts the
    /// connection. This works for receivers that are open to everyone.
    pub fn pair_transient(&mut self) -> Result<Vec<u8>> {
        self.pair_for_a_session(Setup::transient(TRANSIENT_PIN))
    }

    /// Pairs with the password of an AirPlay 2 receiver, and encrypts the
    /// connection.
    ///
    /// If the password is wrong, the error says that a password is needed.
    pub fn pair_with_password(&mut self, password: &str) -> Result<Vec<u8>> {
        self.pair_for_a_session(Setup::transient_with_password(password))
    }

    fn pair_for_a_session(&mut self, mut setup: Setup) -> Result<Vec<u8>> {
        let m2 = self.pairing("/pair-setup", 4, setup.m1())?;
        let m4 = self.pairing("/pair-setup", 4, setup.m3(&m2)?)?;
        let secret = setup.m4(&m4)?;
        self.seal(channel::control(&secret));
        Ok(secret)
    }

    /// Proves an earlier pairing with a PIN, and encrypts the connection.
    pub fn verify(&mut self, credentials: &Paired) -> Result<Vec<u8>> {
        let mut verify = Verify::new(credentials);
        let m2 = self.pairing("/pair-verify", 3, verify.m1())?;
        let m4 = self.pairing("/pair-verify", 3, verify.m3(&m2)?)?;
        let secret = verify.m4(&m4)?.to_vec();
        self.seal(channel::control(&secret));
        Ok(secret)
    }

    /// Asks the receiver to show a PIN.
    pub fn start_pin(&mut self) -> Result<()> {
        self.exchange(Request::http("POST", "/pair-pin-start"))
            .map_err(turned_away)?;
        Ok(())
    }

    /// Pairs with the PIN that the receiver shows.
    pub fn pair_pin(&mut self, pin: &str) -> Result<Credentials> {
        let mut setup = Setup::new(pin);
        let m2 = self.pairing("/pair-setup", 3, setup.m1())?;
        let m4 = self.pairing("/pair-setup", 3, setup.m3(&m2)?)?;
        setup.m4(&m4)?;
        let m6 = self.pairing("/pair-setup", 3, setup.m5()?)?;
        Ok(Credentials::paired(setup.m6(&m6)?).with_code(pin))
    }
}

impl Connection {
    /// What the receiver asks for by HTTP Digest.
    fn asked_for(&self) -> &'static str {
        if self.has_password {
            "its password"
        } else {
            "the code it shows"
        }
    }

    /// What it needs, asking by HTTP Digest for what it isn't given.
    fn needs(&self) -> Error {
        if self.has_password {
            Error::NeedsPassword
        } else {
            Error::NeedsPin
        }
    }

    /// Tests whether the receiver accepts `password`.
    ///
    /// An AirPlay 2 receiver gets it as the PIN of transient pairing. An
    /// AirPlay 1 receiver gets it with HTTP Digest.
    pub fn try_password(&mut self, password: &str, airplay2: bool) -> Result<()> {
        self.has_password = true;
        self.digest = Some(password.to_owned());
        let tried = if airplay2 {
            self.pair_with_password(password).map(drop)
        } else {
            match self.exchange(Request::http("GET", "/playback-info")) {
                // Its answer is to the password, whatever it is.
                Ok(_) | Err(Error::Status { .. }) => Ok(()),
                Err(err) => Err(err),
            }
        };
        tried.map_err(|err| match err {
            Error::NeedsPassword => Error::pairing("the password is wrong"),
            err => err,
        })
    }
}

/// What `response` asks for, if it's 401 asking for a code by Digest.
fn asks_for_code(response: &Response) -> Option<Challenge> {
    if response.status() != 401 {
        return None;
    }
    response
        .header("WWW-Authenticate")
        .and_then(Challenge::parse)
}

/// A pairing request answered `403 Forbidden`: the receiver lets only
/// some senders in, and not this one.
fn turned_away(err: Error) -> Error {
    match err {
        Error::Status { status: 403, .. } => Error::Refused,
        err => err,
    }
}

/// Write a request, which is to go whole within `REPLY_TIMEOUT`, and read
/// what comes back, which is to come whole within it after.
fn round_trip<S>(link: &mut Link<S>, reader: &mut Reader, request: &[u8]) -> Result<Response>
where
    S: Read + Write + ReadTimeout + WriteTimeout,
{
    link.deadline(REPLY_TIMEOUT);
    link.write_all(request)?;
    link.deadline(REPLY_TIMEOUT);
    let response = reader
        .read(link)?
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::UnexpectedEof))?;
    Ok(response)
}

#[cfg(test)]
#[path = "tests/connection.rs"]
mod tests;
