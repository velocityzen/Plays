//! MOO/1, the message format that extensions and servers use over a WebSocket.
//!
//! A message has a first line that says what it is, then headers, then a body,
//! which is usually JSON. The answer to a request is any number of `CONTINUE`
//! messages, then one `COMPLETE` message, all with the number of the request.
//! Each side numbers its own requests.

use serde_json::Value;

const JSON: &str = "application/json";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Verb {
    Request,
    /// An answer, with more to come.
    Continue,
    /// The last answer.
    Complete,
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Message {
    pub(crate) verb: Verb,
    /// What's asked for, or how it's answered.
    pub(crate) name: String,
    pub(crate) id: u64,
    /// Null where there's none, or it isn't JSON.
    pub(crate) body: Value,
}

impl Message {
    pub(crate) fn request(id: u64, name: &str, body: Value) -> Self {
        Self::new(Verb::Request, name, id, body)
    }

    /// The last answer to the request `id`.
    pub(crate) fn complete(id: u64, name: &str, body: Value) -> Self {
        Self::new(Verb::Complete, name, id, body)
    }

    pub(crate) fn new(verb: Verb, name: &str, id: u64, body: Value) -> Self {
        Self {
            verb,
            name: name.to_owned(),
            id,
            body,
        }
    }

    /// From `bytes`, or what's wrong with them.
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, String> {
        let end = bytes
            .windows(2)
            .position(|pair| pair == b"\n\n")
            .ok_or("a message with no end to its head")?;
        let (head, body) = (&bytes[..end], &bytes[end + 2..]);
        let head = std::str::from_utf8(head).map_err(|_| "a head that isn't text")?;
        let mut lines = head.split('\n');
        let first = lines.next().unwrap_or_default();
        let (verb, name) = first
            .strip_prefix("MOO/1 ")
            .and_then(|rest| rest.split_once(' '))
            .ok_or_else(|| format!("a message starting {first:?}"))?;
        let verb = match verb {
            "REQUEST" => Verb::Request,
            "CONTINUE" => Verb::Continue,
            "COMPLETE" => Verb::Complete,
            verb => return Err(format!("a message to {verb:?}")),
        };
        let headers: Vec<(&str, &str)> = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(key, value)| (key.trim(), value.trim()))
            .collect();
        let header = |name: &str| {
            let named = |(key, _): &&(&str, &str)| key.eq_ignore_ascii_case(name);
            headers.iter().find(named).map(|(_, value)| *value)
        };
        let id = header("Request-Id")
            .and_then(|id| id.parse().ok())
            .ok_or("a message with no Request-Id")?;
        let body = match header("Content-Type") {
            Some(JSON) => serde_json::from_slice(body).map_err(|err| format!("a body: {err}"))?,
            _ => Value::Null,
        };
        Ok(Self::new(verb, name, id, body))
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        let verb = match self.verb {
            Verb::Request => "REQUEST",
            Verb::Continue => "CONTINUE",
            Verb::Complete => "COMPLETE",
        };
        let head = format!("MOO/1 {verb} {}\nRequest-Id: {}\n", self.name, self.id);
        if self.body.is_null() {
            return format!("{head}\n").into_bytes();
        }
        let body = self.body.to_string();
        let length = body.len();
        format!("{head}Content-Length: {length}\nContent-Type: {JSON}\n\n{body}").into_bytes()
    }
}

#[cfg(test)]
#[path = "tests/moo_fuzz.rs"]
mod fuzz;
#[cfg(test)]
#[path = "tests/moo_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/moo.rs"]
mod tests;
