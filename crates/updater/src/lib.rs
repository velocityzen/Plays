//! Updates an app that is installed on macOS, Linux or Windows.
//!
//! The crate needs only the name of the app, its version, the address of its
//! feed, and the public keys. A feed is a file on a web server that lists the
//! releases of the app. Each line of it has a signature. There are three
//! steps:
//!
//! 1. [`Updater::check`] reads the feed, and returns the newer version if
//!    there is one.
//! 2. [`Updater::download`] downloads the update and prepares it in the folder
//!    of the installed app. If the feed has a delta, which contains only the
//!    changes since the running version, the updater tries it first.
//! 3. [`Staged::install`] replaces the installed app. The new version runs
//!    after the next start of the app.
//!
//! The updater checks the signature of the feed, the size and the SHA-256 of
//! each download, and each file in it. On macOS, it also checks the code
//! signature.
//!
//! With the `release` feature, the crate also contains the program `updater`.
//! It creates the key pair, the update files and the signed feed of a release.
//!
//! # Examples
//!
//! ```no_run
//! use std::sync::atomic::AtomicBool;
//!
//! use updater::{Config, Install, Updater};
//!
//! fn update(config: Config) -> updater::Result<()> {
//!     let updater = Updater::new(config);
//!     let Some(found) = updater.check()? else {
//!         println!("This is the newest version.");
//!         return Ok(());
//!     };
//!     println!("Version {} needs {} bytes.", found.version, found.size());
//!     let install = Install::here()?;
//!     let mut progress = |progress: updater::Progress| {
//!         println!("{} of {} bytes", progress.done, progress.total);
//!     };
//!     let cancel = AtomicBool::new(false);
//!     updater.download(&found, &install, &mut progress, &cancel)?.install()
//! }
//! ```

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

/// The configuration of an [`Updater`].
#[derive(Clone, Debug)]
pub struct Config {
    /// The name of the app, as the feed contains it.
    pub app: String,
    /// The version that runs now.
    pub version: Version,
    /// The address of the feed.
    pub feed: Url,
    /// The public keys that can sign the feed.
    pub keys: Keys,
    /// The platform to update, which is usually the result of [`platform`].
    pub platform: String,
    /// The folder for downloads. They stay there until the update is
    /// installed.
    pub downloads: PathBuf,
    /// The file that stores the date of the newest feed that was read.
    ///
    /// The updater refuses a feed with an earlier date. This protects against
    /// a server that hides a new release.
    pub newest: PathBuf,
}

/// Finds, downloads and prepares updates.
pub struct Updater {
    config: Config,
    client: Client,
}

/// A newer version of the app, which has an update for this platform.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// The version number.
    pub version: Version,
    /// All releases for this platform after the running version, with the
    /// newest first.
    pub releases: Vec<Release>,
    whole: (Url, File),
    /// The delta from the running version, if the feed has one.
    delta: Option<(Url, File)>,
}

impl Found {
    /// Returns the size of the download in bytes. If there is a delta from the
    /// running version, this is its size.
    pub fn size(&self) -> u64 {
        self.delta.as_ref().unwrap_or(&self.whole).1.size
    }
}

/// The progress of a download.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    /// The number of bytes that arrived.
    pub done: u64,
    /// The number of bytes in the complete download.
    pub total: u64,
}

/// An update that is ready to install.
#[derive(Debug)]
pub struct Staged {
    install: Install,
    downloads: PathBuf,
}

impl Updater {
    /// Creates an updater. This does not use the network.
    pub fn new(config: Config) -> Self {
        let client = Client::new(&format!("{}/{}", config.app, config.version));
        Self { config, client }
    }

    /// Reads the feed, and returns the newest version if it is newer than the
    /// running one.
    ///
    /// Returns `None` if there is no newer version for this platform.
    ///
    /// # Errors
    ///
    /// Returns an error if the feed cannot be read, is not signed by one of
    /// the keys, is expired, or is older than an earlier one.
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

    /// Downloads the update `found`, and prepares it in the folder of
    /// `install`.
    ///
    /// If there is a delta from the running version, the updater tries it
    /// first. If this fails, the updater downloads the whole app. `progress`
    /// is called for each part that arrives. It starts again from 0 for a
    /// second download. Set `cancel` to `true` from another thread to stop.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Permission`] if the folder of the app is not writable,
    /// and [`Error::Cancelled`] if `cancel` became `true`. Also returns an
    /// error if the download fails or is not correct.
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
                Ok(()) => return self.staged(install),
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(err) => log::warn!(
                    "the delta to {} didn't apply, so downloading it whole: {err}",
                    found.version
                ),
            }
        }
        self.fetch_and_apply(found, &found.whole, false, install, progress, cancel)?;
        self.staged(install)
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
    fn staged(&self, install: &Install) -> Result<Staged> {
        checked(install)?;
        Ok(Staged {
            install: install.clone(),
            downloads: self.config.downloads.clone(),
        })
    }
}

impl Staged {
    /// Replaces the installed app with the update, and removes the downloads.
    ///
    /// The running app does not change. The new version runs after the next
    /// start. On macOS, this method checks the code signature again first,
    /// because another user could change the prepared files in the meantime.
    ///
    /// # Errors
    ///
    /// Returns an error if the code signature is not correct, or if the files
    /// cannot be replaced.
    pub fn install(self) -> Result<()> {
        checked(&self.install)?;
        self.install.swap(&self.install.staging())?;
        forget(&self.downloads);
        Ok(())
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
