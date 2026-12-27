//! The source of a player: a local file or a network stream.
//!
//! This module also lists the media files of a folder, and finds the file
//! before and after a file.

use std::ffi::OsStr;
use std::fmt;
use std::fs::{self, DirEntry, FileType};
use std::path::{Path, PathBuf};

use file_types::STREAM_SCHEMES;

/// Returns the media files directly in `folder`, sorted by path. Hidden files
/// are left out. The result is empty if the folder cannot be read.
///
/// This can be slow on a network drive. Do not call it on the UI thread.
pub fn media_in(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| is_media(Path::new(&entry.file_name())))
        .filter(is_file)
        .map(|entry| entry.path())
        .collect();
    files.sort();
    files
}

/// Returns `true` if `entry` is a file, or a link to a file.
///
/// The answer comes from the listing of the folder, which is fast on a network
/// drive. Only a link needs one more access.
pub fn is_file(entry: &DirEntry) -> bool {
    is(entry, FileType::is_file, Path::is_file)
}

/// Returns `true` if `entry` is a folder, or a link to a folder. It works in
/// the same way as [`is_file`].
pub fn is_folder(entry: &DirEntry) -> bool {
    is(entry, FileType::is_dir, Path::is_dir)
}

fn is(entry: &DirEntry, listed: fn(&FileType) -> bool, followed: fn(&Path) -> bool) -> bool {
    match entry.file_type() {
        Ok(kind) if kind.is_symlink() => {
            let path = entry.path();
            #[cfg(any(test, feature = "testing"))]
            FOLLOWED.lock().unwrap().push(path.clone());
            followed(&path)
        }
        Ok(kind) => listed(&kind),
        Err(_) => false,
    }
}

/// The links that [`is_file`] and [`is_folder`] followed, for tests.
#[cfg(any(test, feature = "testing"))]
pub static FOLLOWED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Returns whether `path` is a video file or an audio file, from its
/// extension. Returns `None` if Plays does not open this format.
pub fn kind_of(path: &Path) -> Option<file_types::Kind> {
    let extension = path.extension()?.to_str()?;
    file_types::format_of(extension).map(|format| format.kind)
}

/// A file of a format Plays opens (`file_types::FORMATS`), and not hidden.
fn is_media(path: &Path) -> bool {
    let hidden = path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with('.'));
    let known = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| file_types::format_of(e).is_some());
    known && !hidden
}

/// The media files around a file in its folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Neighbors {
    /// The media file before it, by name.
    pub previous: Option<PathBuf>,
    /// The media file after it, by name.
    pub next: Option<PathBuf>,
    /// The next episode of the same series.
    ///
    /// Its name is the same up to a number, and that number is one higher. For
    /// example, `Show 10.mkv` comes after `Show 9.mkv`.
    pub next_episode: Option<PathBuf>,
    /// Every media file in the folder, sorted by name.
    pub all: Vec<PathBuf>,
}

/// The episode after the file `name` among `names`, its folder's: the media
/// file whose name is the same as its own up to a number and one more there,
/// padded or not, whatever follows it, such as an episode's title:
/// `Show 9.mkv`'s is `Show 10.mkv`, `S01E09`'s `S01E10`. Where several are,
/// the one the same furthest in, so `S01E02` comes after `S01E01` before
/// `S02E01` does, then the first by name.
fn next_episode<'a>(name: &OsStr, names: &[&'a OsStr]) -> Option<&'a OsStr> {
    (names.iter())
        .filter_map(|&other| {
            let at = numbered_after(name.as_encoded_bytes(), other.as_encoded_bytes())?;
            Some((at, other))
        })
        .min_by_key(|&(at, _)| std::cmp::Reverse(at))
        .map(|(_, other)| other)
}

/// Where `name`'s number starts, where `other` is the same up to it and
/// one more there.
fn numbered_after(name: &[u8], other: &[u8]) -> Option<usize> {
    let same = name.iter().zip(other).take_while(|(a, b)| a == b).count();
    let start = same - digits(name[..same].iter().rev());
    let number = |name: &[u8]| -> Option<u64> {
        let run = &name[start..];
        std::str::from_utf8(&run[..digits(run.iter())])
            .ok()?
            .parse()
            .ok()
    };
    (number(other)? == number(name)?.checked_add(1)?).then_some(start)
}

/// How many digits `bytes` starts with.
fn digits<'a>(bytes: impl Iterator<Item = &'a u8>) -> usize {
    bytes.take_while(|byte| byte.is_ascii_digit()).count()
}

/// A file or stream to play.
///
/// The [`Display`](fmt::Display) output is safe for logs. It leaves out the
/// user name, the password and the query of a URL, because these can contain
/// secrets. Use [`address`](Self::address) for the complete URL.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// The path of a local file.
    File(PathBuf),
    /// The URL of a network stream. Its scheme is in lower case.
    Url(String),
}

impl Source {
    /// Reads the URL of a stream that the user typed or pasted. Spaces around
    /// it are removed.
    ///
    /// # Errors
    ///
    /// Returns a message for the user if the text is not the URL of a stream
    /// that can be opened.
    pub fn parse_url(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("Enter the address of a stream".into());
        }
        let Some((scheme, rest)) = text.split_once("://") else {
            return Err(
                "That doesn't look like a URL; it should start with https:// or similar".into(),
            );
        };
        let scheme = scheme.to_ascii_lowercase();
        if !STREAM_SCHEMES.contains(&scheme.as_str()) {
            return Err(format!("{scheme}:// streams aren't supported"));
        }
        if rest.is_empty() || rest.starts_with('/') {
            return Err("The URL is missing a host name".into());
        }
        if text.chars().any(char::is_whitespace) {
            return Err("URLs can't contain spaces".into());
        }
        if text.chars().any(char::is_control) {
            return Err("URLs can't contain control characters".into());
        }
        Ok(Self::Url(format!("{scheme}://{rest}")))
    }

    /// Creates a source from a command line argument: the URL of a stream, or
    /// else the path of a file.
    pub fn from_arg(arg: PathBuf) -> Self {
        match arg.to_str().map(Self::parse_url) {
            Some(Ok(url)) => url,
            _ => Self::File(arg),
        }
    }

    /// Creates a source from a URL that the system asked the application to
    /// open.
    ///
    /// A `file://` URL becomes a file, or a folder. Returns `None` if the URL
    /// is not supported.
    pub fn from_open_url(text: &str) -> Option<Self> {
        match url::Url::parse(text) {
            Ok(url) if url.scheme() == "file" => file_at(&url).map(Self::File),
            _ => Self::parse_url(text).ok(),
        }
    }

    /// Returns the text that opens this source again with
    /// [`addressed`](Self::addressed).
    ///
    /// This is the path of the file, or the complete URL. The URL can contain
    /// a user name and a password, so do not show it or write it to a log.
    pub fn address(&self) -> String {
        match self {
            Self::File(path) => address(path),
            Self::Url(url) => url.clone(),
        }
    }

    /// Creates a source from a text that [`address`](Self::address) returned.
    pub fn addressed(address: &str) -> Self {
        Self::from_open_url(address).unwrap_or_else(|| Self::File(address.into()))
    }

    /// Returns `true` if the source is a network stream.
    pub fn is_network(&self) -> bool {
        matches!(self, Self::Url(_))
    }

    /// Returns the folder that contains the file. Returns `None` for a stream.
    pub fn folder(&self) -> Option<&Path> {
        let Self::File(path) = self else {
            return None;
        };
        let folder = path.parent()?;
        // A bare file name is in the current folder.
        Some(if folder.as_os_str().is_empty() {
            Path::new(".")
        } else {
            folder
        })
    }

    /// Returns the media files around this file.
    ///
    /// `files` are the sorted media files of the same folder, from
    /// [`media_in`]. This file does not need to be one of them. The result is
    /// empty for a stream.
    pub fn neighbors_among(&self, files: &[PathBuf]) -> Neighbors {
        let Self::File(path) = self else {
            return Neighbors::default();
        };
        let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
            return Neighbors::default();
        };
        let names: Vec<_> = files.iter().filter_map(|file| file.file_name()).collect();
        let before = names.partition_point(|&other| other < name);
        let after = names.partition_point(|&other| other <= name);
        Neighbors {
            previous: before.checked_sub(1).map(|i| folder.join(names[i])),
            next: names.get(after).map(|other| folder.join(other)),
            next_episode: next_episode(name, &names).map(|other| folder.join(other)),
            all: names.iter().map(|other| folder.join(other)).collect(),
        }
    }

    /// Returns the path or URL in the form that FFmpeg opens.
    pub fn location(&self) -> &Path {
        match self {
            Self::File(path) => path,
            Self::Url(url) => Path::new(url),
        }
    }

    /// Returns a short name to show to the user: the name of the file, or the
    /// host and the last part of the path of a URL.
    pub fn name(&self) -> String {
        match self {
            Self::File(path) => path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string()),
            Self::Url(url) => {
                let (host, path) = url_parts(url);
                match path.rsplit('/').find(|s| !s.is_empty()) {
                    Some(last) => format!("{host}/{last}"),
                    None => host.to_string(),
                }
            }
        }
    }

    /// Returns the short [`name`](Self::name) without the file name extension.
    /// Returns `None` if the name has no extension.
    pub fn name_without_extension(&self) -> Option<String> {
        let stem = |name: &str| {
            let name = Path::new(name);
            name.extension()?;
            name.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
        };
        match self {
            Self::File(_) => stem(&self.name()),
            Self::Url(url) => {
                let (host, path) = url_parts(url);
                let last = path.rsplit('/').find(|s| !s.is_empty())?;
                Some(format!("{host}/{}", stem(last)?))
            }
        }
    }
}

/// Writes the path of a file, or a URL without its user name, password and
/// query.
impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(path) => write!(f, "{}", path.display()),
            Self::Url(url) => {
                let scheme = url.split_once("://").map_or("", |(s, _)| s);
                let (host, path) = url_parts(url);
                write!(f, "{scheme}://{host}{path}")
            }
        }
    }
}

/// The host (with port, without user info) and the path (without query or
/// fragment) of a URL.
fn url_parts(url: &str) -> (&str, &str) {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let (authority, path) = rest.find('/').map_or((rest, ""), |i| rest.split_at(i));
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    (host, path)
}

/// Returns `path` as text that [`addressed`] can read back.
///
/// This is the path itself if it is valid UTF-8. Otherwise it is a `file://`
/// URL with encoded bytes. A relative path that is not valid UTF-8 cannot
/// become a URL. Its invalid bytes are replaced, and the text no longer names
/// the file.
pub fn address(path: &Path) -> String {
    match path.to_str() {
        Some(text) => text.to_owned(),
        None => url::Url::from_file_path(path)
            .map_or_else(|()| path.to_string_lossy().into_owned(), String::from),
    }
}

/// Returns `true` if `path` contains a zero byte.
///
/// No real path contains one, but a `file://` URL with `%00` does. Refuse such
/// a path, because the program panics if it uses the name for a thread or for
/// a window on Wayland.
pub fn contains_nul(path: &Path) -> bool {
    path.as_os_str().as_encoded_bytes().contains(&0)
}

/// Returns the path of the local file that a `file://` URL names. Returns
/// `None` if the URL names no local file, or if the path contains a zero byte.
pub fn file_at(url: &url::Url) -> Option<PathBuf> {
    url.to_file_path().ok().filter(|path| !contains_nul(path))
}

/// Returns the path from a text that [`address`] returned.
pub fn addressed(address: &str) -> PathBuf {
    match url::Url::parse(address) {
        Ok(url) if url.scheme() == "file" => file_at(&url).unwrap_or_else(|| address.into()),
        _ => address.into(),
    }
}

/// Stores a path in a serialized form such as JSON, for `#[serde(with)]`.
///
/// The path has the form that [`address`] returns, so that a path that is not
/// valid UTF-8 can be stored too.
pub mod as_address {
    use std::path::{Path, PathBuf};

    use serde::{Deserialize, Deserializer, Serializer};

    /// Writes `path` as text.
    ///
    /// # Errors
    ///
    /// Returns an error if the serializer fails.
    pub fn serialize<S: Serializer>(path: &Path, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&super::address(path))
    }

    /// Reads a path from text.
    ///
    /// # Errors
    ///
    /// Returns an error if the value is not text.
    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<PathBuf, D::Error> {
        String::deserialize(from).map(|text| super::addressed(&text))
    }
}

#[cfg(test)]
#[path = "tests/source.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/source_properties.rs"]
mod properties;
