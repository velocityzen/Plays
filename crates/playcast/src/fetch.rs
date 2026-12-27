//! Fetching over HTTP, in the way of a streaming device.
//!
//! A response is read in small pieces, so that the emulated network can limit
//! the speed. Each fetch is recorded for the window.

use std::io::Read;
use std::time::{Duration, Instant};

use ureq::Agent;
use ureq::http::header;
use ureq::tls::{Certificate, RootCerts, TlsConfig};
use url::Url;

/// The largest number of bytes that one read returns.
pub const PIECE: usize = 16 * 1024;

const CONNECT: Duration = Duration::from_secs(10);
const ANSWER: Duration = Duration::from_secs(20);
/// The longest a fetch goes without a byte coming.
const READ: Duration = Duration::from_secs(20);

/// An HTTP client.
#[derive(Clone)]
pub struct Client(Agent);

impl Default for Client {
    fn default() -> Self {
        Self::with(TlsConfig::default())
    }
}

impl Client {
    /// Creates a client that accepts only servers with the certificate
    /// `certificate`, given as PEM text.
    ///
    /// Returns an error if the text is not a certificate.
    pub fn with_certificate(certificate: &str) -> Result<Self, Error> {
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

    /// Requests `url` and returns the body of the response, ready to read.
    ///
    /// `range` is the first and the last byte position to fetch. If the last
    /// position is `None`, the range goes to the end. If `range` is `None`,
    /// the whole content is requested.
    ///
    /// Returns an error if the server cannot be reached, or if the HTTP status
    /// is not a success.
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

/// The body of an HTTP response.
pub struct Body {
    /// The length of the whole content in bytes, or `None` if the server does
    /// not report it. For a range, this is still the length of the whole
    /// content.
    pub whole: Option<u64>,
    /// Whether the server can send ranges of the content.
    pub ranged: bool,
    /// The content type that the server reports.
    pub kind: Option<String>,
    reader: Box<dyn Read + Send>,
}

impl Body {
    /// Reads the next piece of the body, with at most [`PIECE`] bytes.
    ///
    /// Returns an empty vector at the end of the body. Returns an error if the
    /// server stops sending.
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

/// The reason why a fetch failed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Error {
    /// The server responded with this HTTP status, which is not a success.
    Status(u16),
    /// The connection failed, or the server stopped sending. The text is the
    /// reason.
    Failed(String),
    /// The content is not what was expected, such as a playlist that cannot be
    /// parsed. The text is the reason.
    Unreadable(String),
}

impl Error {
    /// Returns `true` if another try cannot succeed.
    ///
    /// This is the case for HTTP status 400 to 499, and for content that is
    /// not what was expected.
    pub fn is_permanent(&self) -> bool {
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

/// A finished fetch, as the window lists it.
#[derive(Clone, PartialEq, Debug)]
pub struct Fetched {
    /// The name of the fetched file, or the range of it.
    pub name: String,
    /// The index of the version that the content belongs to, or `None` if it
    /// belongs to none.
    pub version: Option<usize>,
    /// The number of fetched bytes.
    pub bytes: u64,
    /// The time when the fetch started.
    pub started: Instant,
    /// The duration of the fetch.
    pub took: Duration,
    /// The reason for the failure, or `None` if the fetch succeeded.
    pub failed: Option<String>,
}

impl Fetched {
    /// Returns the average speed in bits per second, or `None` if the fetch
    /// took no time.
    pub fn throughput(&self) -> Option<f64> {
        let took = self.took.as_secs_f64();
        (took > 0.0).then_some(self.bytes as f64 * 8.0 / took)
    }
}

/// Returns the name that the window shows for `url`.
///
/// This is the last part of the path, or the whole URL if the path has no file
/// name.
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
