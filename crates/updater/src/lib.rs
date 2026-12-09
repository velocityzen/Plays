//! An app updating itself, on macOS, Linux and Windows. Knows nothing of
//! the app beyond its name, version, feed and keys.
//!
//! - `feed`: the releases, newest first, read as they come down to the
//!   running version; each line signed with minisign on its own
//! - `fetch`: HTTPS in bounds; downloads hashed as they come
//! - `package`: update files, whole or a delta from a version, file by
//!   file, each checked as it's written
//! - `install`: where the app is installed, and swapping an update in
//!
//! [`Updater::check`] finds an update; [`Updater::download`] downloads
//! it, the delta from the running version first if the feed has one, and
//! puts it together beside the install, apart from other users'; and
//! [`Staged::install`] swaps it in, for the app to run once it starts
//! again, its code signature checked again first on macOS.

#![deny(unsafe_code)]

mod error;
pub mod feed;
mod fetch;
pub mod hash;
mod install;
#[cfg(target_os = "macos")]
#[path = "lib+macos.rs"]
mod macos;
pub mod package;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{SystemTime, UNIX_EPOCH};

pub use error::{Error, NotInstalled, Result};
pub use feed::{Feed, Keys, Release, platform};
pub use install::{Install, Os};
pub use semver::Version;
pub use url::Url;

use feed::File;
use fetch::Client;

/// What an app checks for updates with.
#[derive(Clone, Debug)]
pub struct Config {
    /// The app's name, as its feed has it.
    pub app: String,
    /// The running version.
    pub version: Version,
    /// The feed's URL.
    pub feed: Url,
    pub keys: Keys,
    /// The platform's downloads to take, `platform()` unless a test says.
    pub platform: String,
    /// Where downloads are kept until they're installed.
    pub downloads: PathBuf,
    /// Where when the newest feed read was published is kept: one
    /// published before it, as one held back would be, isn't taken.
    pub newest: PathBuf,
}

pub struct Updater {
    config: Config,
    client: Client,
}

/// A newer version, which the feed has an update to for this platform.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub version: Version,
    /// Each release for this platform since the running version, newest
    /// first, with its notes in Markdown.
    pub releases: Vec<Release>,
    whole: (Url, File),
    /// The delta from the running version, if the feed has one.
    delta: Option<(Url, File)>,
}

impl Found {
    /// How many bytes it takes to download: the delta's, if there's one.
    pub fn size(&self) -> u64 {
        self.delta.as_ref().unwrap_or(&self.whole).1.size
    }

    /// Whether there's a delta to it from the running version.
    pub fn has_delta(&self) -> bool {
        self.delta.is_some()
    }
}

/// How far a download has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
}

/// An update put together beside the install, to swap in.
#[derive(Debug)]
pub struct Staged {
    install: Install,
    version: Version,
    downloads: PathBuf,
}

impl Updater {
    pub fn new(config: Config) -> Self {
        let client = Client::new(&format!("{}/{}", config.app, config.version));
        Self { config, client }
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Read the feed, as far as the running version, and check it: the
    /// newer version it has, if any.
    pub fn check(&self) -> Result<Option<Found>> {
        let config = &self.config;
        let mut lines = self.client.open(&config.feed)?;
        let read =
            feed::read_header(&mut lines, &config.keys, &config.app, now()).and_then(|header| {
                self.newest(header.published)?;
                feed::read_releases(lines, header, &config.keys, &config.app, &config.version)
            });
        let feed = match read {
            Ok(Some(feed)) => feed,
            Ok(None) => return Ok(None),
            // What's read is what comes over the network.
            Err(Error::Io(err)) => {
                return Err(Error::Network {
                    url: config.feed.to_string(),
                    message: err.to_string(),
                });
            }
            Err(err) => return Err(err),
        };
        // A release may be for some platforms alone, as a fix for one OS
        // is: those for others are passed over.
        let releases: Vec<Release> = feed
            .releases
            .into_iter()
            .filter(|release| release.downloads.contains_key(&config.platform))
            .collect();
        let Some(newest) = releases.first() else {
            return Ok(None);
        };
        let download = &newest.downloads[&config.platform];
        let whole = (download.whole.url(&config.feed)?, download.whole.clone());
        let delta = download
            .deltas
            .get(&config.version.to_string())
            .map(|delta| Ok::<_, Error>((delta.url(&config.feed)?, delta.clone())))
            .transpose()?;
        Ok(Some(Found {
            version: newest.version.clone(),
            releases,
            whole,
            delta,
        }))
    }

    /// Download `found`'s update and put it together beside `install`:
    /// the delta from the running version first, if there's one, and the
    /// whole update if anything about the delta fails. `progress` is told
    /// how far each download has come.
    pub fn download(
        &self,
        found: &Found,
        install: &Install,
        progress: &mut dyn FnMut(Progress),
        cancel: &AtomicBool,
    ) -> Result<Staged> {
        install.check_writable()?;
        fs::create_dir_all(&self.config.downloads)?;
        install.clean();
        if let Some(delta) = &found.delta {
            match self.fetch_and_apply(found, delta, true, install, progress, cancel) {
                Ok(()) => return self.staged(found, install),
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(err) => log::warn!(
                    "the delta to {} didn't apply, so downloading it whole: {err}",
                    found.version
                ),
            }
        }
        self.fetch_and_apply(found, &found.whole, false, install, progress, cancel)?;
        self.staged(found, install)
    }

    /// Download `file` from `url` and apply it beside `install`: as a
    /// delta from it, if `delta`.
    fn fetch_and_apply(
        &self,
        found: &Found,
        (url, file): &(Url, File),
        delta: bool,
        install: &Install,
        progress: &mut dyn FnMut(Progress),
        cancel: &AtomicBool,
    ) -> Result<()> {
        let config = &self.config;
        let name = if delta {
            format!(
                "{}-{}-{}.update",
                config.version, found.version, config.platform
            )
        } else {
            format!("{}-{}.update", found.version, config.platform)
        };
        let downloaded = config.downloads.join(name);
        let total = file.size;
        let mut told = |done| progress(Progress { done, total });
        self.client
            .download(url, file, &downloaded, &mut told, cancel)?;
        let staging = install.staging();
        package::remove(&staging);
        let base = delta.then(|| install.path());
        let applied = package::apply(&downloaded, base, &found.version.to_string(), &staging);
        if applied.is_err() {
            // As it is, it never will.
            package::remove(&downloaded);
        }
        applied
    }

    /// The update put together beside `install`, once its code signature
    /// holds.
    fn staged(&self, found: &Found, install: &Install) -> Result<Staged> {
        checked(install)?;
        Ok(Staged {
            install: install.clone(),
            version: found.version.clone(),
            downloads: self.config.downloads.clone(),
        })
    }
}

impl Staged {
    pub fn version(&self) -> &Version {
        &self.version
    }

    pub fn install_path(&self) -> &Path {
        self.install.path()
    }

    /// Swap it in for the install: the app runs it once it starts again,
    /// from the same place. Its code signature is checked again first, as
    /// what's staged may have changed since: put together hours before,
    /// in a folder others who can write beside the install could change.
    /// The downloads it was made from go.
    pub fn install(self) -> Result<()> {
        checked(&self.install)?;
        self.install.swap(&self.install.staging())?;
        forget(&self.downloads);
        Ok(())
    }

    /// Throw it away.
    pub fn discard(self) {
        self.install.clean();
    }
}

/// That the update put together beside `install` holds its code
/// signature, signed by the team that signed the install, on macOS; else
/// it's thrown away. Elsewhere the feed's signature is all there is.
#[cfg_attr(
    not(target_os = "macos"),
    allow(clippy::unnecessary_wraps, unused_variables)
)]
fn checked(install: &Install) -> Result<()> {
    #[cfg(target_os = "macos")]
    if let Err(err) = macos::check_code_signature(install.path(), &install.staging()) {
        install.clean();
        return Err(err);
    }
    Ok(())
}

/// The downloads in `folder` gone.
fn forget(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        package::remove(&entry.path());
    }
}

impl Updater {
    /// That a feed `published` then is no older than the newest read
    /// before, which it is now if it's newer. Where that's kept can't be
    /// read or written, it's taken as it comes.
    fn newest(&self, published: u64) -> Result<()> {
        let path = &self.config.newest;
        let newest = fs::read_to_string(path)
            .ok()
            .and_then(|text| text.trim().parse::<u64>().ok());
        match newest {
            Some(newest) if published < newest => Err(Error::Older),
            Some(newest) if published == newest => Ok(()),
            _ => {
                let written = path
                    .parent()
                    .map_or(Ok(()), fs::create_dir_all)
                    .and_then(|()| fs::write(path, published.to_string()));
                if let Err(err) = written {
                    log::debug!("updater: {}: {err}", path.display());
                }
                Ok(())
            }
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

#[cfg(test)]
#[path = "tests/updater.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/support.rs"]
mod support;
