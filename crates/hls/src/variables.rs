//! Playlist variables, as defined in RFC 8216bis, section 4.4.2.3.
//!
//! An `EXT-X-DEFINE` tag defines a variable. Each `{$name}` in a later line is
//! a reference to it, which the parser replaces with the value.

use std::borrow::Cow;
use std::collections::BTreeMap;

use url::Url;

use crate::{Attributes, Error};

/// How many bytes variables may put into one line: far more than an
/// address or a tag takes.
const MAX_LINE: usize = 64 << 10;

/// How many bytes variables may put into a playlist: as many as the
/// longest playlist Plays reads has. Without an end, a playlist of a few
/// thousand references to one long value would fill the memory.
const MAX_PLAYLIST: usize = 16 << 20;

/// The variables that a playlist defines.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Variables(BTreeMap<String, String>);

/// How many bytes variables put into a playlist's lines so far.
#[derive(Debug, Default)]
pub(crate) struct Replaced(usize);

impl Variables {
    /// Returns the value of the variable `name`.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    /// Define the variable that `list`, an `EXT-X-DEFINE` tag's attributes,
    /// names: as its `VALUE`, as `imported` has it (`IMPORT`, of a media
    /// playlist from its master's), or as the query parameter of its name
    /// in `url`, where the playlist came from (`QUERYPARAM`).
    pub(crate) fn define(
        &mut self,
        list: &str,
        url: &Url,
        imported: Option<&Variables>,
    ) -> Result<(), Error> {
        let attributes = Attributes::parse(list);
        let bad = || Error::BadDefine(list.to_owned());
        let undefined = |name: &str| Error::Undefined(name.to_owned());
        let (name, value) = if let Some(name) = attributes.get("NAME") {
            (name, attributes.get("VALUE").ok_or_else(bad)?.to_owned())
        } else if let Some(name) = attributes.get("IMPORT") {
            let value = imported.and_then(|imported| imported.get(name));
            (name, value.ok_or_else(|| undefined(name))?.to_owned())
        } else if let Some(name) = attributes.get("QUERYPARAM") {
            let mut pairs = url.query_pairs();
            let value = pairs.find(|(key, _)| key == name).map(|(_, value)| value);
            (name, value.ok_or_else(|| undefined(name))?.into_owned())
        } else {
            return Err(bad());
        };
        if !is_name(name) || self.get(name).is_some() {
            return Err(bad());
        }
        self.0.insert(name.to_owned(), value);
        Ok(())
    }

    /// `line` with each reference to a variable, `{$name}`, replaced by its
    /// value: an error if one is not defined, or if they put more into the
    /// line, or with what's `so_far` into the playlist, than they may.
    pub(crate) fn replace<'a>(
        &self,
        line: &'a str,
        so_far: &mut Replaced,
    ) -> Result<Cow<'a, str>, Error> {
        if !line.contains("{$") {
            return Ok(Cow::Borrowed(line));
        }
        let mut replaced = String::with_capacity(line.len());
        let mut rest = line;
        let mut put = 0;
        while let Some(at) = rest.find("{$") {
            replaced.push_str(&rest[..at]);
            let after = &rest[at + 2..];
            // Looked for only as far as a name goes: a line can have any
            // number of references left open.
            let end = after.bytes().position(|byte| !in_name(byte));
            match end.map(|end| after.split_at(end)) {
                Some((name, rest_after)) if is_name(name) && rest_after.starts_with('}') => {
                    let value = self
                        .get(name)
                        .ok_or_else(|| Error::Undefined(name.to_owned()))?;
                    put += value.len();
                    so_far.0 += value.len();
                    if put > MAX_LINE || so_far.0 > MAX_PLAYLIST {
                        return Err(Error::TooLong(name.to_owned()));
                    }
                    replaced.push_str(value);
                    rest = &rest_after[1..];
                }
                // Not a reference: kept as written.
                _ => {
                    replaced.push_str("{$");
                    rest = after;
                }
            }
        }
        replaced.push_str(rest);
        Ok(Cow::Owned(replaced))
    }
}

/// Whether `name` is a variable's name: letters, digits, `-` and `_`.
fn is_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(in_name)
}

fn in_name(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
}

#[cfg(test)]
#[path = "tests/variables.rs"]
mod tests;
