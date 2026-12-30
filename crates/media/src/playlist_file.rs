//! Playlist files in the formats M3U (`.m3u`, `.m3u8`) and PLS (`.pls`).
//!
//! A playlist file lists files and streams to play one after another. An HLS
//! playlist also has the extension `.m3u8`, but it describes one stream.
//! FFmpeg plays it, so this module does not read it as a list.

use std::fs::File;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Component, Path, PathBuf};

use url::{Host, Url};

use super::decoder;
use super::source::{Source, contains_nul, file_at, media_in};

/// The file name extensions of playlist files, in lower case.
pub const EXTENSIONS: [&str; 3] = ["m3u", "m3u8", "pls"];

/// A playlist longer than this isn't read.
const MAX_BYTES: usize = 4 << 20;

/// How deep playlists listing playlists are followed.
const MAX_DEPTH: usize = 4;

/// Returns `true` if `path` has the extension of a playlist file.
pub fn is_playlist_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            EXTENSIONS
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        })
}

/// Returns `true` if `url` is the HTTP address of a playlist that [`fetch`]
/// can read. Its path ends with `.m3u` or `.pls`.
///
/// An address that ends with `.m3u8` is nearly always an HLS stream. The
/// result is therefore `false`, and you open it as a stream.
pub fn is_playlist_url(url: &str) -> bool {
    let Ok(url) = Url::parse(url) else {
        return false;
    };
    let path = url.path().to_ascii_lowercase();
    matches!(url.scheme(), "http" | "https") && (path.ends_with(".m3u") || path.ends_with(".pls"))
}

/// Reads the playlist file at `path`, and returns the files and streams that
/// it lists, in order.
///
/// Relative paths start at the folder of the playlist. A playlist in the list
/// is replaced by its own entries, and a folder by its media files. Entries
/// that cannot be opened are left out.
///
/// Returns `None` if the file cannot be read, is larger than 4 MiB, or is an
/// HLS playlist. Open an HLS playlist as a stream.
///
/// This reads the disk, and the network for playlists at a URL. Do not call it
/// on the UI thread.
pub fn read(path: &Path) -> Option<Vec<Source>> {
    read_at(path, 0)
}

/// Downloads the playlist at `url`, and returns the streams that it lists, in
/// order.
///
/// It works in the same way as [`read`]. Relative addresses start at the
/// address that the playlist came from, after redirects.
///
/// This waits for the network. Do not call it on the UI thread.
pub fn fetch(url: &str) -> Option<Vec<Source>> {
    fetch_at(url, 0)
}

fn read_at(path: &Path, depth: usize) -> Option<Vec<Source>> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_BYTES {
        log::warn!("{} is too long to read as a playlist", path.display());
        return None;
    }
    let entries = entries(&text(&bytes))?;
    let folder = path.parent().unwrap_or(Path::new(""));
    let base = Base::Folder(folder);
    Some(listed(&entries, &base, depth))
}

fn fetch_at(url: &str, depth: usize) -> Option<Vec<Source>> {
    let fetched = match decoder::fetch_small(url, None, MAX_BYTES) {
        Ok(Some(fetched)) => fetched,
        Ok(None) => {
            log::warn!("{url} is too long to read as a playlist");
            return None;
        }
        Err(err) => {
            log::warn!("could not read the playlist: {err:#}");
            return None;
        }
    };
    let entries = entries(&text(&fetched.body))?;
    let base = Url::parse(&fetched.location)
        .or_else(|_| Url::parse(url))
        .ok()?;
    Some(listed(&entries, &Base::Url(&base), depth))
}

/// What `entries` name from `base`, playlists among them read and folders
/// listed, while `depth` allows.
fn listed(entries: &[String], base: &Base, depth: usize) -> Vec<Source> {
    let mut sources = Vec::new();
    for entry in entries {
        let Some(source) = resolve(entry, base) else {
            log::warn!("a playlist lists {entry:?}, which isn't a file or a stream");
            continue;
        };
        let inner = match &source {
            _ if depth >= MAX_DEPTH => None,
            Source::File(path) if path.is_dir() => {
                Some(media_in(path).into_iter().map(Source::File).collect())
            }
            Source::File(path) if is_playlist_file(path) => read_at(path, depth + 1),
            Source::Url(url) if is_playlist_url(url) => fetch_at(url, depth + 1),
            _ => None,
        };
        match inner {
            Some(inner) => sources.extend(inner),
            None => sources.push(source),
        }
    }
    sources
}

/// Decodes the bytes of a playlist to text.
///
/// The byte order mark at the start selects the encoding, if there is one.
/// Otherwise the text is UTF-8, or the encoding that it most likely has,
/// because old `.m3u` files use others.
pub fn text(bytes: &[u8]) -> String {
    let (encoding, mark) = ffmpeg_safe::encoding_of(bytes, true, None);
    encoding
        .decode_without_bom_handling(&bytes[mark..])
        .0
        .into_owned()
}

/// Returns the entries in the text of a playlist, in order, as they are
/// written.
///
/// The format is PLS if the first line is `[playlist]`, otherwise M3U. Returns
/// `None` for an HLS playlist, which has tags that start with `#EXT-X-`.
pub fn entries(text: &str) -> Option<Vec<String>> {
    let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let first = lines.clone().next().unwrap_or_default();
    if first.eq_ignore_ascii_case("[playlist]") {
        return Some(pls(lines));
    }
    if lines.clone().any(|line| line.starts_with("#EXT-X-")) {
        return None;
    }
    Some(
        lines
            .filter(|line| !line.starts_with('#'))
            .map(str::to_owned)
            .collect(),
    )
}

/// A `.pls` file's `FileN=` entries, by `N`; the same `N` twice, the first.
fn pls<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut files: Vec<(u64, String)> = lines
        .filter_map(|line| {
            let (key, value) = line.split_once('=')?;
            let key = key.trim();
            let number = key
                .get(..4)
                .filter(|start| start.eq_ignore_ascii_case("file"))
                .and_then(|_| key[4..].parse().ok())?;
            let value = value.trim();
            (!value.is_empty()).then(|| (number, value.to_owned()))
        })
        .collect();
    files.sort_by_key(|(number, _)| *number);
    files.dedup_by_key(|(number, _)| *number);
    files.into_iter().map(|(_, file)| file).collect()
}

/// The place of a playlist, where its relative entries start.
pub enum Base<'a> {
    /// The folder of a playlist file.
    Folder(&'a Path),
    /// The address of a playlist from the network.
    Url(&'a Url),
}

/// Returns the file or stream that `entry` of a playlist at `base` names.
///
/// Returns `None` for an entry that cannot be opened:
///
/// - An address with a scheme that is not supported.
/// - A path that contains a zero byte.
/// - A Windows path with a drive or a network share, on another system.
///
/// A playlist from the network cannot name a file on this computer. A playlist
/// from the internet also cannot name this computer, a device on the local
/// network, or a raw TCP, UDP or RTP address. The check only looks at the host
/// in the address. A redirect or a DNS name can therefore still lead to the
/// local network.
pub fn resolve(entry: &str, base: &Base) -> Option<Source> {
    let source = named(entry, base)?;
    match (base, &source) {
        (Base::Url(base), Source::Url(url)) if is_public(base) => may_name(url).then_some(source),
        _ => Some(source),
    }
}

/// What `entry`, from a playlist at `base`, names, as `resolve` has it,
/// wherever that is.
fn named(entry: &str, base: &Base) -> Option<Source> {
    let entry = entry.trim();
    if entry.contains("://") {
        if entry
            .get(..7)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("file://"))
        {
            let Base::Folder(_) = base else {
                return None;
            };
            let url = Url::parse(entry).ok()?;
            return file_at(&url).map(Source::File);
        }
        return Source::parse_url(entry).ok();
    }
    match base {
        Base::Folder(folder) => {
            let path = local_path(entry).filter(|path| !contains_nul(path))?;
            Some(Source::File(lexical(&folder.join(path))))
        }
        Base::Url(base) => {
            let joined = base.join(&entry.replace('\\', "/")).ok()?;
            Source::parse_url(joined.as_str()).ok()
        }
    }
}

/// Whether a playlist on the internet may name the stream at `url`: one
/// on the internet too, by a scheme that asks a server for it, not raw
/// TCP or UDP, which would have Plays send what it's told to a port, or
/// listen on one. Its host is taken as written: a name the LAN's DNS
/// gives a LAN address, or an HTTP redirect, can still take FFmpeg there.
fn may_name(url: &str) -> bool {
    Url::parse(url)
        .is_ok_and(|url| !matches!(url.scheme(), "tcp" | "udp" | "rtp") && is_public(&url))
}

/// Whether `url`'s host is on the internet, as its name or address says:
/// not this computer, nor the LAN by an address of its own, a name of one
/// word, or one under `.local`.
fn is_public(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(ip)) => is_public_v4(ip),
        Some(Host::Ipv6(ip)) => is_public_v6(ip),
        // An address in a URL whose scheme the `url` crate keeps the host
        // of as written, as `rtmp://127.0.0.1/`.
        Some(Host::Domain(name)) => match name.parse::<IpAddr>() {
            Ok(IpAddr::V4(ip)) => is_public_v4(ip),
            Ok(IpAddr::V6(ip)) => is_public_v6(ip),
            Err(_) => is_public_name(name),
        },
        None => false,
    }
}

/// Whether `name` is a host on the internet's: of a domain, not under
/// `localhost` or `.local`, and with no number for its last label, as
/// `2130706433` or `127.1` would be read as an address.
fn is_public_name(name: &str) -> bool {
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    let Some((_, last)) = name.rsplit_once('.') else {
        return false;
    };
    let number = last.starts_with("0x") || last.bytes().all(|byte| byte.is_ascii_digit());
    let local = ["localhost", "local"].contains(&last);
    !(number || local)
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [first, second, ..] = ip.octets();
    // 100.64.0.0/10, a carrier's own network.
    let shared = first == 100 && second & 0xC0 == 64;
    !(ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || shared)
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    match ip.to_ipv4_mapped() {
        Some(ip) => is_public_v4(ip),
        None => {
            !(ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_unique_local()
                || ip.is_unicast_link_local())
        }
    }
}

/// `path` with each `..` taking the folder before it with it, as written,
/// its `.` left out as its components leave it out: so `/music/lists/../a.flac` is `/music/a.flac`,
/// the file it's kept as and resumed from, as `to_m3u` names it.
fn lexical(path: &Path) -> PathBuf {
    let mut parts: Vec<Component> = Vec::new();
    for part in path.components() {
        match part {
            Component::ParentDir => match parts.last() {
                Some(Component::Normal(_)) => {
                    parts.pop();
                }
                // Above the root is the root.
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => parts.push(part),
            },
            _ => parts.push(part),
        }
    }
    parts.iter().collect()
}

/// Returns the text of an M3U playlist of `sources`, in UTF-8, to save in
/// `folder`.
///
/// A file on the same disk gets a path relative to `folder`. A file on another
/// disk gets its full path. If the path cannot be read back correctly, for
/// example because it contains a line break, the file gets its `file://` URL.
/// A stream gets its URL, with any password in it.
///
/// This reads the disk. Do not call it on the UI thread.
pub fn to_m3u(sources: &[Source], folder: &Path) -> String {
    let disk = disk_of(folder);
    let mut text = String::from("#EXTM3U\n");
    for source in sources {
        text.push_str(&written_entry(source, folder, disk));
        text.push('\n');
    }
    text
}

/// How `to_m3u` names `source`, from `folder`, on `disk`.
fn written_entry(source: &Source, folder: &Path, disk: Option<u64>) -> String {
    let path = match source {
        Source::File(path) => path,
        Source::Url(url) => return url.clone(),
    };
    let near = disk.is_some() && disk_of(path) == disk;
    let plain = near
        .then(|| relative(path, folder))
        .flatten()
        .unwrap_or_else(|| path.clone());
    match plain.to_str() {
        Some(line) if reads_back(line, path, folder) => line.to_owned(),
        _ => Url::from_file_path(path)
            .map(String::from)
            .unwrap_or_else(|()| path.display().to_string()),
    }
}

/// Whether `line`, in a playlist in `folder`, is read back as `path`.
fn reads_back(line: &str, path: &Path, folder: &Path) -> bool {
    !line.is_empty()
        && !line.starts_with('#')
        && !line.contains(['\n', '\r'])
        && resolve(line, &Base::Folder(folder)) == Some(Source::File(path.to_owned()))
}

/// `path` from `folder`, both in full: `../a.flac` from the folder beside
/// it, say.
fn relative(path: &Path, folder: &Path) -> Option<PathBuf> {
    if !path.is_absolute() || !folder.is_absolute() {
        return None;
    }
    let (path, folder) = (lexical(path), lexical(folder));
    let shared = (path.components())
        .zip(folder.components())
        .take_while(|(a, b)| a == b)
        .count();
    let up = folder.components().count() - shared;
    let relative: PathBuf = std::iter::repeat_n(Component::ParentDir, up)
        .chain(path.components().skip(shared))
        .collect();
    (relative != Path::new("")).then_some(relative)
}

/// The disk `path` is on, if it's there.
fn disk_of(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|metadata| metadata.dev())
}

/// `entry` as a path here. A playlist made on Windows separates folders
/// with backslashes, and may name a drive, which only Windows has.
fn local_path(entry: &str) -> Option<PathBuf> {
    if cfg!(windows) {
        return Some(PathBuf::from(entry));
    }
    let bytes = entry.as_bytes();
    let drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if drive || entry.starts_with("\\\\") {
        return None;
    }
    Some(PathBuf::from(entry.replace('\\', "/")))
}

#[cfg(test)]
#[path = "tests/playlist_file.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/playlist_file_properties.rs"]
mod properties;
