//! The feed, which lists the releases of an app with the newest first.
//!
//! A feed is a file in the JSON Lines format. The first line is the header,
//! and each other line is a release:
//!
//! ```text
//! {"signature":"untrusted comment: …\nRU…\ntrusted comment: plays\n…","header":{"app":"plays","latest":"0.3.0","published":…,"expires":…}}
//! {"signature":"…","release":{"version":"0.3.0","published":…,"notes":"…","downloads":{…}}}
//! {"signature":"…","release":{"version":"0.2.0",…}}
//! ```
//!
//! # Signatures
//!
//! Each line contains a minisign signature of its JSON text. The trusted
//! comment of the signature is the name of the app. This prevents that a line
//! for another app with the same key is accepted.
//!
//! # Order
//!
//! The versions must go down from line to line, and the first one must be the
//! latest version in the header. This prevents that somebody adds or moves a
//! release. If a line is missing, only its notes are missing. The reader stops
//! at the first version that is not newer than the running one, so it does not
//! download the whole feed.
//!
//! # Releases
//!
//! The notes are in Markdown. For each platform, a release has the whole app,
//! and can have deltas from earlier versions. A release can be for some
//! platforms only.

use std::collections::BTreeMap;
use std::io::{BufRead, Read};

use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use url::Url;

use crate::hash;
use crate::{Error, Result};

/// The most the header's line may be, in bytes.
const HEADER_LIMIT: u64 = 16 << 10;
/// The most a release's line may be.
const RELEASE_LIMIT: u64 = 1 << 20;

const HEADER: &str = "header";
const RELEASE: &str = "release";

/// A line: a record, the header or a release, and minisign's signature of
/// its JSON as it is in the line.
#[derive(Deserialize)]
struct Line<'a> {
    signature: String,
    #[serde(borrow)]
    header: Option<&'a RawValue>,
    #[serde(borrow)]
    release: Option<&'a RawValue>,
}

/// The first line of a feed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Header {
    /// The name of the app.
    pub app: String,
    /// The latest version of the app.
    pub latest: Version,
    /// The time when the feed was published, in seconds since 1970 (UTC).
    pub published: u64,
    /// The time when the feed expires, in seconds since 1970 (UTC). An old
    /// feed can hide a newer release, so the reader refuses it after this
    /// time.
    pub expires: u64,
}

/// A release of the app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Release {
    /// The version number.
    pub version: Version,
    /// The time when it was published, in seconds since 1970 (UTC).
    pub published: u64,
    /// The release notes, in Markdown.
    #[serde(default)]
    pub notes: String,
    /// The downloads by platform. The keys have the format of [`platform`].
    #[serde(default)]
    pub downloads: BTreeMap<String, Download>,
}

/// The downloads of one release for one platform.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Download {
    /// The whole app.
    #[serde(flatten)]
    pub whole: File,
    /// The deltas by the version that they update.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deltas: BTreeMap<String, File>,
}

/// A file to download.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct File {
    /// The address, which is absolute or relative to the address of the feed.
    pub url: String,
    /// The size in bytes.
    pub size: u64,
    /// The SHA-256 of the file, as hexadecimal text.
    pub sha256: String,
}

impl File {
    /// Returns the absolute address of the file. `base` is the address of the
    /// feed.
    ///
    /// # Errors
    ///
    /// Returns an error if the address is not valid.
    pub fn url(&self, base: &Url) -> Result<Url> {
        base.join(&self.url)
            .map_err(|err| Error::Feed(format!("{}: {err}", self.url)))
    }
}

/// The part of a feed that is newer than the running version.
#[derive(Clone, Debug, PartialEq)]
pub struct Feed {
    /// The header of the feed.
    pub header: Header,
    /// The releases that are newer than the running version, with the newest
    /// first.
    pub releases: Vec<Release>,
}

/// Returns the name of this platform, such as `macos-aarch64` or
/// `linux-x86_64`. It contains the operating system and the processor.
pub fn platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// The public keys that can sign a feed.
///
/// There is usually one. While you replace a key, use the old one and the new
/// one together.
#[derive(Clone)]
pub struct Keys(Vec<PublicKey>);

impl Keys {
    /// Reads minisign public keys.
    ///
    /// Each key is the text of a `.pub` file, or only its line that starts
    /// with `RW`.
    ///
    /// # Errors
    ///
    /// Returns an error if a key is not valid, or if there are no keys.
    pub fn parse<'a>(keys: impl IntoIterator<Item = &'a str>) -> Result<Self> {
        let keys = keys
            .into_iter()
            .map(|key| {
                let key = key.trim();
                let parsed = if key.contains('\n') {
                    PublicKey::decode(key)
                } else {
                    PublicKey::from_base64(key)
                };
                parsed
                    .map_err(|err| Error::Signature(format!("a key the app has isn't one: {err}")))
            })
            .collect::<Result<Vec<_>>>()?;
        if keys.is_empty() {
            return Err(Error::Signature(
                "the app has no key to check it with".into(),
            ));
        }
        Ok(Self(keys))
    }

    /// Checks that one of the keys signed `bytes`, and returns the trusted
    /// comment of the `signature`.
    ///
    /// # Errors
    ///
    /// Returns an error if the signature is not valid, or if none of the keys
    /// made it.
    pub fn verify(&self, bytes: &[u8], signature: &str) -> Result<String> {
        let signature = Signature::decode(signature)
            .map_err(|_| Error::Signature("it isn't a minisign signature".into()))?;
        let mut why = None;
        for key in &self.0 {
            match key.verify(bytes, &signature, false) {
                Ok(()) => return Ok(signature.trusted_comment().to_owned()),
                Err(minisign_verify::Error::UnexpectedKeyId) => {}
                Err(err) => why = Some(err.to_string()),
            }
        }
        Err(Error::Signature(
            why.unwrap_or_else(|| "no key the app has made it".into()),
        ))
    }
}

impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Keys({})", self.0.len())
    }
}

/// Reads the feed of `app` up to the version `running`.
///
/// `now` is the current time in seconds since 1970. Returns `None` if there is
/// no newer version.
///
/// # Errors
///
/// Returns an error if the feed is not valid, is expired, belongs to another
/// app, or has a line that none of the `keys` signed.
pub fn read(
    mut lines: impl BufRead,
    keys: &Keys,
    app: &str,
    running: &Version,
    now: u64,
) -> Result<Option<Feed>> {
    let header = read_header(&mut lines, keys, app, now)?;
    read_releases(lines, header, keys, app, running)
}

/// Reads the first line of the feed of `app`.
///
/// `now` is the current time in seconds since 1970.
///
/// # Errors
///
/// Returns an error if the header is not valid, is expired, belongs to another
/// app, or is not signed by one of the `keys`.
pub fn read_header(lines: &mut impl BufRead, keys: &Keys, app: &str, now: u64) -> Result<Header> {
    let first = line(lines, HEADER_LIMIT)?.ok_or_else(|| Error::Feed("it's empty".into()))?;
    let header: Header = signed(&first, HEADER, keys, app, "the header")?;
    if header.app != app {
        return Err(Error::Feed(format!("it's {}'s", header.app)));
    }
    if now > header.expires {
        return Err(Error::Expired);
    }
    Ok(header)
}

/// Reads the releases that follow `header`, up to the version `running`.
///
/// Returns `None` if there is no newer version.
///
/// # Errors
///
/// Returns an error if a line is not valid, is in the wrong order, belongs to
/// another app, or is not signed by one of the `keys`.
pub fn read_releases(
    mut lines: impl BufRead,
    header: Header,
    keys: &Keys,
    app: &str,
    running: &Version,
) -> Result<Option<Feed>> {
    if header.latest <= *running {
        return Ok(None);
    }
    let mut releases: Vec<Release> = Vec::new();
    loop {
        let said = releases.last().map_or_else(
            || "the latest release".to_owned(),
            |release| format!("the release before {}", release.version),
        );
        let Some(line) = line(&mut lines, RELEASE_LIMIT)? else {
            if releases.is_empty() {
                return Err(Error::Feed(format!("it ends before {said}")));
            }
            break;
        };
        let release: Release = signed(&line, RELEASE, keys, app, &said)?;
        let in_order = match releases.last() {
            None => release.version == header.latest,
            Some(newer) => release.version < newer.version,
        };
        if !in_order {
            return Err(Error::Feed(format!("{said} is {}", release.version)));
        }
        if release.version <= *running {
            break;
        }
        check_downloads(&release)?;
        releases.push(release);
    }
    Ok(Some(Feed { header, releases }))
}

/// The record `name` in `line`, `what` in the feed, once its signature
/// holds by one of `keys` and is `app`'s.
fn signed<T: DeserializeOwned>(
    line: &[u8],
    name: &str,
    keys: &Keys,
    app: &str,
    what: &str,
) -> Result<T> {
    let (signature, record) = record(line, name, what)?;
    let signed_for = keys
        .verify(record.as_bytes(), &signature)
        .map_err(|err| match err {
            Error::Signature(why) => Error::Signature(format!("{what}: {why}")),
            err => err,
        })?;
    if signed_for != app {
        return Err(Error::Feed(format!("{what} is signed for {signed_for}")));
    }
    parse(record.as_bytes(), what)
}

/// The signature in `line`, `what` in the feed, and the JSON of its record
/// `name`, as it is in the line.
fn record<'a>(line: &'a [u8], name: &str, what: &str) -> Result<(String, &'a str)> {
    let Line {
        signature,
        header,
        release,
    } = parse(line, what)?;
    let record = if name == HEADER { header } else { release };
    let record = record.ok_or_else(|| Error::Feed(format!("{what}: the line has no {name}")))?;
    Ok((signature, record.get()))
}

/// The next line, `\n` left off, if it's no more than `limit` bytes.
fn line(lines: &mut impl BufRead, limit: u64) -> Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    lines
        .by_ref()
        .take(limit + 1)
        .read_until(b'\n', &mut line)?;
    if line.last() == Some(&b'\n') {
        line.pop();
    } else if line.len() as u64 > limit {
        return Err(Error::Feed(format!("a line is over {limit} bytes")));
    }
    Ok((!line.is_empty()).then_some(line))
}

fn parse<'a, T: Deserialize<'a>>(line: &'a [u8], what: &str) -> Result<T> {
    serde_json::from_slice(line).map_err(|err| Error::Feed(format!("{what}: {err}")))
}

/// That each of `release`'s downloads has a SHA-256 that is one.
fn check_downloads(release: &Release) -> Result<()> {
    let check = |what: &str, file: &File| {
        if hash::parse(&file.sha256).is_none() {
            return Err(Error::Feed(format!("{what}'s SHA-256 isn't one")));
        }
        Ok(())
    };
    for (platform, download) in &release.downloads {
        check(
            &format!("{} for {platform}", release.version),
            &download.whole,
        )?;
        for (from, delta) in &download.deltas {
            check(
                &format!("{} for {platform} from {from}", release.version),
                delta,
            )?;
        }
    }
    Ok(())
}

/// Creates the line for `header`.
///
/// `sign` gets the JSON text, and returns its minisign signature. The trusted
/// comment must be the name of the app.
///
/// # Errors
///
/// Returns the error of `sign`.
pub fn header_line<E>(
    header: &Header,
    sign: impl FnOnce(&str) -> std::result::Result<String, E>,
) -> std::result::Result<String, E> {
    signed_line(
        HEADER,
        &serde_json::to_string(header).expect("a header is JSON"),
        sign,
    )
}

/// Creates the line for `release`.
///
/// `sign` gets the JSON text, and returns its minisign signature. The trusted
/// comment must be the name of the app.
///
/// # Errors
///
/// Returns the error of `sign`.
pub fn release_line<E>(
    release: &Release,
    sign: impl FnOnce(&str) -> std::result::Result<String, E>,
) -> std::result::Result<String, E> {
    signed_line(
        RELEASE,
        &serde_json::to_string(release).expect("a release is JSON"),
        sign,
    )
}

fn signed_line<E>(
    name: &str,
    record: &str,
    sign: impl FnOnce(&str) -> std::result::Result<String, E>,
) -> std::result::Result<String, E> {
    let signature = serde_json::to_string(&sign(record)?).expect("a signature is JSON");
    Ok(format!("{{\"signature\":{signature},\"{name}\":{record}}}"))
}

/// Joins the line of the header and the lines of the releases into a feed.
pub fn join(header: &str, releases: &[String]) -> String {
    let mut feed = String::new();
    for line in std::iter::once(header).chain(releases.iter().map(String::as_str)) {
        feed.push_str(line);
        feed.push('\n');
    }
    feed
}

/// Reads the header of a feed without a check of its signature.
///
/// # Errors
///
/// Returns an error if the header is not valid.
pub fn header(text: &str) -> Result<Header> {
    let first = text.lines().next().unwrap_or_default();
    let (_, header) = record(first.as_bytes(), HEADER, "the header")?;
    parse(header.as_bytes(), "the header")
}

/// Returns the lines of the releases in a feed, without changes.
///
/// Use this to add a release or to sign the header again. The signatures of
/// the other lines stay correct.
pub fn release_lines(text: &str) -> Vec<String> {
    text.lines()
        .skip(1)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Reads the releases in lines from [`release_lines`], without a check of
/// their signatures.
///
/// # Errors
///
/// Returns an error if a line is not valid.
pub fn releases(releases: &[String]) -> Result<Vec<Release>> {
    releases
        .iter()
        .map(|line| release_record(line).map(|(_, release)| release))
        .collect()
}

/// Reads the release in `line`, and checks its signature.
///
/// # Errors
///
/// Returns an error if the line is not valid, belongs to another app, or is
/// not signed by one of the `keys`.
pub fn release_signed(line: &str, keys: &Keys, app: &str) -> Result<Release> {
    signed(line.as_bytes(), RELEASE, keys, app, "a release")
}

/// Returns the signature and the release in `line`, without a check of the
/// signature.
///
/// # Errors
///
/// Returns an error if the line is not valid.
pub fn release_record(line: &str) -> Result<(String, Release)> {
    let (signature, release) = record(line.as_bytes(), RELEASE, "a release")?;
    Ok((signature, parse(release.as_bytes(), "a release")?))
}

#[cfg(test)]
#[path = "tests/feed.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "tests/feed_properties.rs"]
mod properties;
