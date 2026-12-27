//! Reads subtitle files from disk, with a limit on their size.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

/// Largest size of a subtitle file that [`read`] accepts, in bytes.
///
/// The limit is 64 MiB. The subtitles of a long film are a few megabytes.
pub const MAX_BYTES: u64 = 64 << 20;

/// Number of bytes that [`start`] reads, which is 64 KiB.
///
/// It is enough to recognize the format of a file, and the language of a TTML
/// file.
pub const START_BYTES: u64 = 64 << 10;

/// Reads the whole file at `path`.
///
/// # Errors
///
/// Returns an error if the file cannot be opened or read. Returns an error of
/// the kind [`io::ErrorKind::FileTooLarge`] if the file is longer than
/// [`MAX_BYTES`].
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    read_at_most(path, MAX_BYTES)
}

/// Reads the first [`START_BYTES`] of the file at `path`.
///
/// The result is shorter if the file is shorter.
///
/// # Errors
///
/// Returns an error if the file cannot be opened or read.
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
