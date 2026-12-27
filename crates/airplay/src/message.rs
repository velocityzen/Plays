//! HTTP and RTSP messages, which AirPlay mixes on one connection.
//!
//! A message has a start line, headers, and a body with the length from
//! `Content-Length`. The [`network::http`] module reads the messages and
//! limits their size.

use std::io::{self, Read};

use network::http;

/// A request or a response.
#[derive(Clone, PartialEq, Debug)]
pub struct Message {
    /// The request line or the status line.
    pub start: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Message {
    /// Returns the value of the header `name`. Upper and lower case are equal.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(found, _)| found.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// Returns the three parts of the start line. For a request, they are the
    /// method, the URI and the version. For a response, they are the version,
    /// the status and the reason.
    pub fn words(&self) -> (&str, &str, &str) {
        let mut words = self.start.splitn(3, ' ');
        (
            words.next().unwrap_or_default(),
            words.next().unwrap_or_default(),
            words.next().unwrap_or_default(),
        )
    }

    /// Returns the bytes to send.
    pub fn encode(&self) -> Vec<u8> {
        let mut head = format!("{}\r\n", self.start);
        for (name, value) in &self.headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        if !self.body.is_empty() && self.header("Content-Length").is_none() {
            head.push_str(&format!("Content-Length: {}\r\n", self.body.len()));
        }
        head.push_str("\r\n");
        let mut bytes = head.into_bytes();
        bytes.extend_from_slice(&self.body);
        bytes
    }
}

impl From<http::Message> for Message {
    fn from(message: http::Message) -> Self {
        Self {
            start: message.head.start,
            headers: message.head.headers,
            body: message.body,
        }
    }
}

/// Reads messages from a connection.
///
/// The connection stays open after a message, so the reader keeps the bytes
/// that belong to the next one. A message without `Content-Length` has an
/// empty body.
#[derive(Default)]
pub struct Reader(http::Reader);

impl Reader {
    /// Reads the next message. Returns `None` if the stream ends between two
    /// messages.
    pub fn read(&mut self, stream: impl Read) -> io::Result<Option<Message>> {
        Ok(self.0.read(stream, false)?.map(Message::from))
    }
}

#[cfg(test)]
#[path = "tests/message_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/message.rs"]
mod tests;
