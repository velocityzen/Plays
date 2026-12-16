//! Subtitle files read from disk: whole, as most are, if they're no
//! longer than a subtitle file is; or the start of one alone, enough to
//! say what it is.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

/// A subtitle file longer than this isn't read: a long film's are a few
/// megabytes.
pub const MAX_BYTES: u64 = 64 << 20;

/// How much of a file says what it is: a TTML file's root, with its
/// language, past any prolog.
pub const START_BYTES: u64 = 64 << 10;

/// The file at `path` read whole, if it's no longer than `MAX_BYTES`.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    read_at_most(path, MAX_BYTES)
}

/// The first `START_BYTES` of the file at `path`, all of it where it's
/// shorter.
pub fn start(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(START_BYTES)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The file at `path` read whole, if it's no longer than `max`: one
/// longer is read no further than past it.
fn read_at_most(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(max.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        let message = format!("it's longer than {} MB", max.div_ceil(1 << 20));
        return Err(io::Error::new(io::ErrorKind::FileTooLarge, message));
    }
    Ok(bytes)
}

#[cfg(test)]
#[path = "tests/file.rs"]
mod tests;
