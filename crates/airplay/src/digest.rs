//! HTTP Digest authentication.
//!
//! An AirPlay 1 TV can ask for a code or a password this way, once on each
//! connection. The password is the code or the password, and the user name is
//! `AirPlay`. The module implements RFC 2069, because the challenge of these
//! TVs has no `qop` value.

use md5::{Digest, Md5};

use pairing::hex::hex;

/// The user a TV takes its code from.
pub(crate) const USER: &str = "AirPlay";

/// What a `WWW-Authenticate` header asks for.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Challenge {
    pub realm: String,
    pub nonce: String,
}

impl Challenge {
    /// Reads a `WWW-Authenticate` header.
    ///
    /// Returns `None` if the header does not ask for Digest authentication, or
    /// has no nonce.
    pub fn parse(header: &str) -> Option<Self> {
        let (scheme, rest) = header.trim().split_once(' ')?;
        if !scheme.eq_ignore_ascii_case("Digest") {
            return None;
        }
        let fields = fields(rest)?;
        let field = |name: &str| {
            fields
                .iter()
                .find(|(found, _)| found.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.clone())
        };
        Some(Self {
            realm: field("realm").unwrap_or_default(),
            nonce: field("nonce")?,
        })
    }

    /// Returns the value of the `Authorization` header for the request
    /// `method` to `uri`, with `password`.
    pub fn answer(&self, method: &str, uri: &str, password: &str) -> String {
        format!(
            "Digest username=\"{USER}\", realm=\"{}\", nonce=\"{}\", uri=\"{uri}\", response=\"{}\"",
            self.realm,
            self.nonce,
            response(method, uri, &self.realm, &self.nonce, password),
        )
    }
}

/// RFC 2069's response: of the user, realm and password, then the nonce,
/// then the method and URI.
pub(crate) fn response(
    method: &str,
    uri: &str,
    realm: &str,
    nonce: &str,
    password: &str,
) -> String {
    let md5 = |text: String| hex(&Md5::digest(text.as_bytes()));
    let user = md5(format!("{USER}:{realm}:{password}"));
    let request = md5(format!("{method}:{uri}"));
    md5(format!("{user}:{nonce}:{request}"))
}

/// The `name=value` fields of a header, by commas, values quoted or not;
/// none if a quote isn't closed.
pub(crate) fn fields(text: &str) -> Option<Vec<(String, String)>> {
    let mut fields = Vec::new();
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches([' ', '\t', ',']);
        if rest.is_empty() {
            return Some(fields);
        }
        let (name, after) = rest.split_once('=')?;
        let after = after.trim_start();
        let (value, after) = match after.strip_prefix('"') {
            Some(quoted) => {
                let end = quoted.find('"')?;
                (&quoted[..end], &quoted[end + 1..])
            }
            None => after.split_at(after.find(',').unwrap_or(after.len())),
        };
        fields.push((name.trim().to_owned(), value.trim().to_owned()));
        rest = after;
    }
}

#[cfg(test)]
#[path = "tests/digest.rs"]
mod tests;
