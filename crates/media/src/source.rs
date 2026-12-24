//! What a player plays: a local file or a network stream.

use std::ffi::OsStr;
use std::fmt;
use std::fs::{self, DirEntry, FileType};
use std::path::{Path, PathBuf};

use file_types::STREAM_SCHEMES;

/// The media files directly in `folder`, by name.
///
/// It reads the folder once, and looks no further at entries without a
/// media file's name, nor (usually) at those with one: the listing says
/// what they are, so a folder on a network drive takes one trip, not one a
/// file. Slow there all the same, so not for the UI thread.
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

/// Whether a folder's `entry` is a file, as its listing says: only a link
/// is looked at again, to see what it points at. Each look is a trip to a
/// share far away, so entries are picked by name first.
pub fn is_file(entry: &DirEntry) -> bool {
    is(entry, FileType::is_file, Path::is_file)
}

/// Whether a folder's `entry` is a folder, as `is_file` tells a file.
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

/// For tests: the links `is_file` and `is_folder` followed.
#[cfg(any(test, feature = "testing"))]
pub static FOLLOWED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Whether `path` is a video file or a sound file, by its name; `None` if
/// Plays doesn't open its format.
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

/// The media files before and after a file in its folder, by name, its
/// next episode, and all of them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Neighbors {
    pub previous: Option<PathBuf>,
    pub next: Option<PathBuf>,
    /// The episode after it (`next_episode`), found once, as a block asks
    /// with each frame it draws.
    pub next_episode: Option<PathBuf>,
    /// Every media file in the folder, by name.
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

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    File(PathBuf),
    Url(String),
}

impl Source {
    /// Parse a stream URL that was typed or pasted.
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

    /// A file path, or a URL when given one (for example on the command line).
    pub fn from_arg(arg: PathBuf) -> Self {
        match arg.to_str().map(Self::parse_url) {
            Some(Ok(url)) => url,
            _ => Self::File(arg),
        }
    }

    /// A URL the system asked the app to open: a `file://` URL for a file
    /// or folder opened from Finder or dropped on the Dock icon, or a stream.
    pub fn from_open_url(text: &str) -> Option<Self> {
        match url::Url::parse(text) {
            Ok(url) if url.scheme() == "file" => file_at(&url).map(Self::File),
            _ => Self::parse_url(text).ok(),
        }
    }

    /// What opens it again (`app.open`): the file's path, whole, as
    /// `address` has it, or the URL as given, with any user and
    /// password in it, which showing it leaves out.
    pub fn address(&self) -> String {
        match self {
            Self::File(path) => address(path),
            Self::Url(url) => url.clone(),
        }
    }

    /// The file or stream `address` names, as `Self::address` has it.
    pub fn addressed(address: &str) -> Self {
        Self::from_open_url(address).unwrap_or_else(|| Self::File(address.into()))
    }

    pub fn is_network(&self) -> bool {
        matches!(self, Self::Url(_))
    }

    /// The folder this file is in, to list for `neighbors_among`; none for
    /// a stream.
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

    /// The media files before and after this file in its folder, by name,
    /// its next episode, and all of them, given `files`, the folder's (`media_in`); none for
    /// a stream. It needn't be a media file itself.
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

    /// What FFmpeg opens.
    pub fn location(&self) -> &Path {
        match self {
            Self::File(path) => path,
            Self::Url(url) => Path::new(url),
        }
    }

    /// A short name for the block: the file name, or the host and last path
    /// segment of a URL.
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

    /// Its name without its extension, as a header short of room shows
    /// it: none where its name has none, as a URL's host alone.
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

/// Paths are shown in full. URLs leave out credentials and the query string,
/// which often carries access tokens, so they are safe to log.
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

/// `path` as text that names it whole, as `app.open` takes it: itself,
/// or, its name not UTF-8, its `file://` URL, its bytes percent-encoded.
/// Relative and not UTF-8, it's as near as text comes.
pub fn address(path: &Path) -> String {
    match path.to_str() {
        Some(text) => text.to_owned(),
        None => url::Url::from_file_path(path)
            .map_or_else(|()| path.to_string_lossy().into_owned(), String::from),
    }
}

/// Whether `path` has a zero in it, as no file's path has: one that comes
/// from outside, as `%00` in a `file://` URL does, is refused there, as
/// naming a thread for it panics, and titling a window on Wayland.
pub fn has_zero(path: &Path) -> bool {
    path.as_os_str().as_encoded_bytes().contains(&0)
}

/// The file on this computer the `file://` URL `url` names, if it does.
pub fn file_at(url: &url::Url) -> Option<PathBuf> {
    url.to_file_path().ok().filter(|path| !has_zero(path))
}

/// The path `address` names.
pub fn addressed(address: &str) -> PathBuf {
    match url::Url::parse(address) {
        Ok(url) if url.scheme() == "file" => file_at(&url).unwrap_or_else(|| address.into()),
        _ => address.into(),
    }
}

/// A path in JSON (`#[serde(with)]`), as `address` has it: one whose name
/// isn't UTF-8 can't be there as itself.
pub mod as_address {
    use std::path::{Path, PathBuf};

    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(path: &Path, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&super::address(path))
    }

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
