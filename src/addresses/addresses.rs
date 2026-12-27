//! The parser for addresses that the user types or pastes.
//!
//! Line breaks, commas and spaces separate addresses. A path can contain
//! commas and spaces, and a URL can contain commas. Such a character ends an
//! address only if another address starts after it.
//!
//! The parser never looks for files on the disk, because the disk can be slow
//! or on the network.

use std::path::Path;

use crate::files;
use media::Source;
use media::playlist_file::is_playlist_file;
use media::source::{contains_nul, kind_of};

/// Why a text without any address won't do.
const NONE: &str = "Enter the URL of a stream or the path of a file";

/// Why one that's neither a URL nor a path won't do.
const NOT_AN_ADDRESS: &str =
    "That isn't an address; a URL starts with https:// or similar, and a path with / or ~/";

/// The most of an address that won't do that its error shows.
const SHOWN: usize = 40;

/// Returns the addresses in `text`, in order and as they are written.
///
/// Text that is not an address is also in the list. If each result is on its
/// own line, a second split gives the same list.
pub fn split(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    for line in text.split(['\n', '\r']) {
        let mut rest = line.trim_start_matches(separates);
        while !rest.is_empty() {
            let (address, after) = rest.split_at(end(rest));
            found.push(address.trim_end_matches(separates));
            rest = after.trim_start_matches(separates);
        }
    }
    found
}

/// Returns the files and streams that the addresses in `text` name, in order.
///
/// If an address is not valid, or if there is none, the error says why.
pub fn sources(text: &str) -> Result<Vec<Source>, String> {
    let addresses = split(text);
    if addresses.is_empty() {
        return Err(NONE.into());
    }
    (addresses.into_iter())
        .map(|address| source(address).map_err(|why| format!("{}: {why}", shortened(address))))
        .collect()
}

/// Returns the files and streams that `text` names if it surely contains only
/// addresses.
///
/// Use it for text that the user did not type as addresses, such as the
/// clipboard. A path counts only if it names a file in a format that Plays
/// opens, or a playlist file. A note such as `// a note` looks like a path
/// too.
pub fn surely(text: &str) -> Option<Vec<Source>> {
    let sources = sources(text).ok()?;
    (sources.iter())
        .all(|source| match source {
            Source::File(path) => kind_of(path).is_some() || is_playlist_file(path),
            Source::Url(_) => true,
        })
        .then_some(sources)
}

/// Returns the number of streams and files as text, such as "2 streams and 1
/// file".
pub fn counted(sources: &[Source]) -> String {
    let streams = (sources.iter())
        .filter(|source| source.is_network())
        .count();
    let files = sources.len() - streams;
    let some = |count: usize, one: &str| match count {
        0 => None,
        1 => Some(format!("1 {one}")),
        _ => Some(format!("{count} {one}s")),
    };
    let both: Vec<String> = [some(streams, "stream"), some(files, "file")]
        .into_iter()
        .flatten()
        .collect();
    both.join(" and ")
}

/// Whether `c` stands between two addresses of a line.
fn separates(c: char) -> bool {
    c == ',' || c.is_whitespace()
}

/// Where the address that `rest` starts with ends.
fn end(rest: &str) -> usize {
    if let Some(end) = quoted_end(rest) {
        return end;
    }
    if scheme(rest).is_some_and(|scheme| !scheme.eq_ignore_ascii_case("file")) {
        return url_end(rest);
    }
    // A path has spaces and commas in it, and so may what's no address.
    (rest.char_indices())
        .find(|(at, c)| separates(*c) && starts_address(&rest[at + c.len_utf8()..]))
        .map_or(rest.len(), |(at, _)| at)
}

/// Where the URL `rest` starts with ends: at a space, or at a comma with a
/// space, another address or nothing after it.
fn url_end(rest: &str) -> usize {
    let mut from = 0;
    while let Some(at) = rest[from..].find(separates).map(|at| from + at) {
        let after = rest[at..].trim_start_matches(',');
        if after.is_empty() || after.starts_with(char::is_whitespace) || starts_address(after) {
            return at;
        }
        from = rest.len() - after.len();
    }
    rest.len()
}

/// Where the address in quotes that `rest` starts with ends, its quotes
/// with it, as Finder and shells write a path with spaces.
fn quoted_end(rest: &str) -> Option<usize> {
    let quote = rest.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    if !starts_bare(&rest[1..]) {
        return None;
    }
    let close = 1 + rest[1..].find(quote)?;
    let after = &rest[close + 1..];
    (after.is_empty() || after.starts_with(separates)).then_some(close + 1)
}

/// Whether an address starts `rest`, in quotes or not.
fn starts_address(rest: &str) -> bool {
    starts_bare(rest.strip_prefix(['\'', '"']).unwrap_or(rest))
}

/// Whether an address without quotes starts `rest`.
fn starts_bare(rest: &str) -> bool {
    rest.starts_with('/') || rest.starts_with("~/") || scheme(rest).is_some()
}

/// The scheme of the URL that `rest` starts with, if it does with one.
fn scheme(rest: &str) -> Option<&str> {
    let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || "+-.".contains(c)))?;
    let scheme = &rest[..end];
    (scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && rest[end..].starts_with("://"))
        .then_some(scheme)
}

/// What `address`, one of those split, names; or why it won't do.
fn source(address: &str) -> Result<Source, String> {
    let address = match quoted_end(address) {
        Some(end) => &address[1..end - 1],
        None => address,
    };
    match scheme(address) {
        Some(scheme) if scheme.eq_ignore_ascii_case("file") => Source::from_open_url(address)
            .ok_or_else(|| "That file:// URL names no file on this computer".into()),
        Some(_) => Source::parse_url(address),
        None => {
            let path = Path::new(address);
            if (address == "~" || starts_bare(address)) && !contains_nul(path) {
                Ok(Source::File(files::full(path)))
            } else {
                Err(NOT_AN_ADDRESS.into())
            }
        }
    }
}

/// `address` as an error shows it: up to `SHOWN` characters, then "…".
fn shortened(address: &str) -> String {
    match address.char_indices().nth(SHOWN) {
        Some((at, _)) => format!("{}…", &address[..at]),
        None => address.to_owned(),
    }
}

#[cfg(test)]
#[path = "tests/addresses_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/addresses.rs"]
mod tests;
