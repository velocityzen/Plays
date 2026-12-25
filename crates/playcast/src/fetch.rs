//! Fetching over HTTP, as a device does: what answers is read a piece at a
//! time, so that the network's limit can hold it back; and each fetch is
//! kept, for the window to list.

use std::io::Read;
use std::time::{Duration, Instant};

use ureq::Agent;
use ureq::http::header;
use ureq::tls::{Certificate, RootCerts, TlsConfig};
use url::Url;

/// How much is read at a time.
pub const PIECE: usize = 16 * 1024;

const CONNECT: Duration = Duration::from_secs(10);
const ANSWER: Duration = Duration::from_secs(20);
/// The longest a fetch goes without a byte coming.
const READ: Duration = Duration::from_secs(20);

/// What fetches.
#[derive(Clone)]
pub struct Client(Agent);

impl Default for Client {
    fn default() -> Self {
        Self::with(TlsConfig::default())
    }
}

impl Client {
    /// One that takes `certificate`, as PEM, for its server's, and no
    /// other: an error where it isn't one.
    pub fn proven(certificate: &str) -> Result<Self, Error> {
        let certificate = Certificate::from_pem(certificate.as_bytes())
            .map_err(|err| Error::Unreadable(err.to_string()))?;
        let taken = RootCerts::new_with_certs(&[certificate]);
        Ok(Self::with(TlsConfig::builder().root_certs(taken).build()))
    }

    fn with(tls: TlsConfig) -> Self {
        Self(
            Agent::config_builder()
                .tls_config(tls)
                .http_status_as_error(false)
                .user_agent("PlayCast")
                .timeout_connect(Some(CONNECT))
                .timeout_recv_response(Some(ANSWER))
                .timeout_per_read(Some(READ))
                .build()
                .into(),
        )
    }

    /// What `url` answers: of its bytes, the `range` from the first to the
    /// last if given, or to its end.
    pub fn open(&self, url: &Url, range: Option<(u64, Option<u64>)>) -> Result<Body, Error> {
        let mut request = self.0.get(url.as_str());
        if let Some((first, last)) = range {
            let last = last.map(|last| last.to_string()).unwrap_or_default();
            request = request.header(header::RANGE, format!("bytes={first}-{last}"));
        }
        let answer = request
            .call()
            .map_err(|err| Error::Failed(err.to_string()))?;
        let status = answer.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(Error::Status(status));
        }
        let headers = answer.headers();
        let said = |name| headers.get(name).and_then(|value| value.to_str().ok());
        let length = said(header::CONTENT_LENGTH).and_then(|length| length.parse().ok());
        // `bytes 100-199/1000`: the whole, after the slash.
        let whole = said(header::CONTENT_RANGE)
            .and_then(|range| range.rsplit_once('/'))
            .and_then(|(_, whole)| whole.parse().ok());
        let ranged = status == 206 || said(header::ACCEPT_RANGES) == Some("bytes");
        let kind = said(header::CONTENT_TYPE).map(str::to_owned);
        Ok(Body {
            whole: if status == 206 { whole } else { length },
            ranged,
            kind,
            reader: Box::new(answer.into_body().into_reader()),
        })
    }
}

/// What a fetch answered, to read.
pub struct Body {
    /// How long all of it is, as it says.
    pub whole: Option<u64>,
    /// Whether it's fetched in ranges.
    pub ranged: bool,
    /// Its content type, as it says.
    pub kind: Option<String>,
    reader: Box<dyn Read + Send>,
}

impl Body {
    /// The next piece of it, `PIECE` long at most: none at its end.
    pub fn piece(&mut self) -> Result<Vec<u8>, Error> {
        let mut piece = vec![0; PIECE];
        let read = self
            .reader
            .read(&mut piece)
            .map_err(|err| Error::Failed(err.to_string()))?;
        piece.truncate(read);
        Ok(piece)
    }
}

/// Why a fetch failed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Error {
    /// It answered with this status.
    Status(u16),
    /// It couldn't be reached, or stopped answering.
    Failed(String),
    /// It's not what it was fetched for: a playlist that doesn't parse.
    Unreadable(String),
}

impl Error {
    /// Whether fetching it again gets no further: what's not there, or
    /// not what it was fetched for.
    pub fn for_good(&self) -> bool {
        match self {
            Self::Status(status) => (400..500).contains(status),
            Self::Unreadable(_) => true,
            Self::Failed(_) => false,
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Status(status) => write!(f, "HTTP {status}"),
            Self::Failed(why) | Self::Unreadable(why) => f.write_str(why),
        }
    }
}

/// A fetch, as the window lists it.
#[derive(Clone, PartialEq, Debug)]
pub struct Fetched {
    /// What it fetched: a file's name, or a range of it.
    pub name: String,
    /// The version of the stream it's of.
    pub version: Option<usize>,
    pub bytes: u64,
    pub started: Instant,
    pub took: Duration,
    /// Why it failed, if it did.
    pub failed: Option<String>,
}

impl Fetched {
    /// How fast it came, in bits a second: none for what took no time.
    pub fn throughput(&self) -> Option<f64> {
        let took = self.took.as_secs_f64();
        (took > 0.0).then_some(self.bytes as f64 * 8.0 / took)
    }
}

/// What the window calls what's at `url`: its file's name.
pub fn name(url: &Url) -> String {
    url.path_segments()
        .and_then(|mut segments| segments.next_back())
        .filter(|name| !name.is_empty())
        .unwrap_or(url.as_str())
        .to_owned()
}

#[cfg(test)]
#[path = "tests/fetch.rs"]
mod tests;
