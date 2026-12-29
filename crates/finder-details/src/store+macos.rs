//! Writing the details of a file into its extended attributes.
//!
//! Extended attributes are named values that macOS keeps next to the content of
//! a file. Spotlight reads those whose name starts with [`PREFIX`], as binary
//! property lists.

use std::collections::BTreeMap;
use std::ffi::{CStr, CString};
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::ptr;

use anyhow::{Context as _, Result};
use file_types::{format_of, macos};
use plist::Value as Plist;

use crate::attributes::{Value, attributes};
use media::probe::Probe;

/// What the names of the extended attributes for Spotlight start with.
const PREFIX: &str = "com.apple.metadata:";

/// What the names of the attributes of Plays start with.
const OF_PLAYS: &str = "com_2dubs_plays_";

/// The attribute of macOS that Plays writes too, so that the codecs have the
/// same names for every file.
///
/// Spotlight takes the value of the file for it. For attributes with a single
/// value, such as the size and the color profile, it takes the value that macOS
/// reads from the content.
const CODECS: &str = "kMDItemCodecs";

/// What [`store`] did with a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stored {
    /// It wrote or removed details.
    Changed,
    /// The file has the same details already.
    Unchanged,
}

/// Returns `true` if [`store`] is for files with the extension of `path`:
/// those that macOS reads itself and that Get Info has rows of Plays for.
pub fn can_store(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());
    extension
        .and_then(format_of)
        .is_some_and(macos::stores_details)
}

/// Writes the details of the video at `path` into its extended attributes, and
/// removes those that are no longer right.
///
/// The content of the file and its modification date do not change. This reads
/// the disk, so do not call it on the UI thread.
///
/// # Errors
///
/// Returns an error if FFmpeg cannot open the file, or if the file cannot be
/// changed.
pub fn store(path: &Path) -> Result<Stored> {
    let probe = Probe::of_file_alone(path)?;
    let mut wanted = BTreeMap::new();
    for (name, value) in attributes(&probe) {
        if is_stored(name) {
            wanted.insert(name.to_owned(), encoded(value)?);
        }
    }
    let file = File::at(path)?;
    let old = file.names().context("can't read its attributes")?;
    let mut stored = Stored::Unchanged;
    for name in old.iter().filter(|name| !wanted.contains_key(*name)) {
        file.remove(name)
            .with_context(|| format!("can't remove {name}"))?;
        stored = Stored::Changed;
    }
    for (name, value) in &wanted {
        // An equal value stays, so that no backup copies the file again.
        if old.contains(name) && file.value(name).is_ok_and(|old| old == *value) {
            continue;
        }
        file.set(name, value)
            .with_context(|| format!("can't write {name}"))?;
        stored = Stored::Changed;
    }
    Ok(stored)
}

/// Whether Plays writes the attribute `name`.
fn is_stored(name: &str) -> bool {
    name.starts_with(OF_PLAYS) || name == CODECS
}

/// The value as a binary property list.
fn encoded(value: Value) -> Result<Vec<u8>> {
    let value = match value {
        Value::Number(number) => Plist::Real(number),
        Value::Text(text) => Plist::String(text),
        Value::Texts(texts) => Plist::Array(texts.into_iter().map(Plist::String).collect()),
    };
    let mut bytes = Vec::new();
    plist::to_writer_binary(&mut bytes, &value)?;
    Ok(bytes)
}

/// The extended attributes of a file that Plays writes. Their names are without
/// [`PREFIX`].
struct File(CString);

impl File {
    fn at(path: &Path) -> io::Result<Self> {
        Ok(Self(CString::new(path.as_os_str().as_bytes())?))
    }

    /// The names of those the file has.
    fn names(&self) -> io::Result<Vec<String>> {
        let all = filled(|buffer, size| {
            // SAFETY: the path is a C string, and `buffer` has `size` bytes, or
            // is null and only the size is asked for.
            unsafe { libc::listxattr(self.0.as_ptr(), buffer.cast(), size, 0) }
        })?;
        let names = all.split_inclusive(|byte| *byte == 0);
        Ok(names
            .filter_map(|name| CStr::from_bytes_with_nul(name).ok()?.to_str().ok())
            .filter_map(|name| name.strip_prefix(PREFIX))
            .filter(|name| is_stored(name))
            .map(str::to_owned)
            .collect())
    }

    fn value(&self, name: &str) -> io::Result<Vec<u8>> {
        let name = full(name)?;
        filled(|buffer, size| {
            // SAFETY: as in `names`; the name is a C string too.
            unsafe { libc::getxattr(self.0.as_ptr(), name.as_ptr(), buffer.cast(), size, 0, 0) }
        })
    }

    fn set(&self, name: &str, value: &[u8]) -> io::Result<()> {
        let name = full(name)?;
        // SAFETY: both are C strings, and `value` has as many bytes as it says.
        done(unsafe {
            libc::setxattr(
                self.0.as_ptr(),
                name.as_ptr(),
                value.as_ptr().cast(),
                value.len(),
                0,
                0,
            )
        })
    }

    fn remove(&self, name: &str) -> io::Result<()> {
        let name = full(name)?;
        // SAFETY: both are C strings.
        done(unsafe { libc::removexattr(self.0.as_ptr(), name.as_ptr(), 0) })
    }
}

/// The name of the attribute `name` in the file.
fn full(name: &str) -> io::Result<CString> {
    Ok(CString::new(format!("{PREFIX}{name}"))?)
}

fn done(status: i32) -> io::Result<()> {
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// What `read` puts into a buffer. It returns how many bytes there are, less
/// than 0 if it failed, and is asked for that number first, without a buffer.
fn filled(read: impl Fn(*mut u8, usize) -> isize) -> io::Result<Vec<u8>> {
    let size = |read: isize| usize::try_from(read).map_err(|_| io::Error::last_os_error());
    let mut bytes = vec![0; size(read(ptr::null_mut(), 0))?];
    if !bytes.is_empty() {
        let filled = size(read(bytes.as_mut_ptr(), bytes.len()))?;
        bytes.truncate(filled);
    }
    Ok(bytes)
}

#[cfg(test)]
#[path = "tests/store+macos.rs"]
mod tests;
