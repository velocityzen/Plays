//! The updates from the feed in `resources/updates.json`.
//!
//! A debug build can also use a test feed on this computer, which
//! `script/try-updates` creates.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use parking_lot::Mutex;
use serde::Deserialize;
use updater::{Config, Install, Keys, NotInstalled, Staged, Updater, Url};

use super::{Error, FIRST_CHECK_DELAY, Found, Source};
use crate::files::Folder;
use ui::sentence::capitalized;

/// What `resources/updates.json` says.
#[derive(Deserialize)]
struct Settings {
    /// The feed's URL; none for a Plays that doesn't update itself.
    feed: Option<String>,
    /// The public keys the feed may be signed with, as minisign writes
    /// them.
    #[serde(default)]
    keys: Vec<String>,
}

const SETTINGS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/resources/updates.json"
));

/// The folder of a try of updating, `script/try-updates`'s, in a debug
/// build.
#[cfg(debug_assertions)]
const TRYING: &str = "PLAYS_TRY_UPDATES";

/// A try of updating, as its folder's `try.json` has it: a feed on this
/// machine, signed with a key of its own, updating a stand-in for the
/// install and downloading to a folder of its own, so Plays' own install
/// and downloads are left alone.
#[cfg(debug_assertions)]
#[derive(Deserialize)]
struct Trying {
    feed: String,
    keys: Vec<String>,
    /// The stand-in updated in the install's place.
    install: PathBuf,
    downloads: PathBuf,
    /// How many seconds after starting it first checks.
    first_check: u64,
}

struct Feed {
    updater: Updater,
    install: Install,
    first_check: Duration,
    /// What the last check found.
    found: Mutex<Option<updater::Found>>,
    /// What was downloaded and put together, to swap in.
    staged: Mutex<Option<Staged>>,
}

/// Why Plays doesn't update itself here.
pub(super) enum Off {
    /// Not where Plays is its own to update.
    Not(String),
    /// macOS runs it from a copy of where it was downloaded, till it's
    /// moved.
    Downloaded(String),
}

impl Off {
    pub(super) fn why(self) -> String {
        match self {
            Self::Not(why) | Self::Downloaded(why) => why,
        }
    }
}

impl From<String> for Off {
    fn from(why: String) -> Self {
        Self::Not(why)
    }
}

impl From<&str> for Off {
    fn from(why: &str) -> Self {
        Self::Not(why.into())
    }
}

/// The feed's updates, or why Plays doesn't update itself here; the
/// leftovers of an earlier update cleaned up.
pub(super) fn open() -> Result<Arc<dyn Source>, Off> {
    let settings: Settings = serde_json::from_str(SETTINGS)
        .map_err(|err| format!("resources/updates.json isn't as it should be: {err}"))?;
    let Some(feed) = settings.feed else {
        return Err("this build of Plays doesn't update itself".into());
    };
    let (feed, keys) = parsed(&feed, &settings.keys)?;
    let install = Install::here().map_err(|err| {
        let why = capitalized(&err.to_string());
        if matches!(
            err,
            updater::Error::NotInstalled(NotInstalled::Translocated)
        ) {
            Off::Downloaded(why)
        } else {
            Off::Not(why)
        }
    })?;
    let kept = kept_in(dirs::cache_dir(), &Folder::app())?;
    Ok(made(feed, keys, install, kept, FIRST_CHECK_DELAY))
}

/// The file in the app's folder when the newest feed read was published
/// is kept in.
const NEWEST: &str = "feed-published";

/// Where updates are kept.
pub(super) struct Kept {
    /// Where they're downloaded to till they're installed: in `plays` in
    /// the system's cache.
    pub(super) downloads: PathBuf,
    /// When the newest feed read was published: in the app's own folder,
    /// as one an older feed is held to however the cache is cleared.
    pub(super) newest: PathBuf,
}

/// Where updates are kept, by the system's cache folder, if it has one,
/// and the app's `folder`.
pub(super) fn kept_in(cache: Option<PathBuf>, folder: &Folder) -> Result<Kept, String> {
    let downloads = cache
        .ok_or("there's no folder to download updates to")?
        .join("plays")
        .join("updates");
    let newest = folder
        .file(NEWEST)
        .ok_or("there's no folder to keep when the feed was published in")?;
    Ok(Kept { downloads, newest })
}

/// In a debug build, updates as the try of updating in the folder
/// `PLAYS_TRY_UPDATES` names has them, if it names one.
#[cfg(debug_assertions)]
pub(super) fn trying() -> Option<Result<Arc<dyn Source>, String>> {
    let folder = PathBuf::from(std::env::var_os(TRYING)?);
    Some(tried(&folder))
}

#[cfg(debug_assertions)]
fn tried(folder: &std::path::Path) -> Result<Arc<dyn Source>, String> {
    let path = folder.join("try.json");
    let text = std::fs::read_to_string(&path)
        .map_err(|err| format!("can't read {}: {err}", path.display()))?;
    let trying: Trying = serde_json::from_str(&text)
        .map_err(|err| format!("{} isn't as it should be: {err}", path.display()))?;
    let (feed, keys) = parsed(&trying.feed, &trying.keys)?;
    log::info!(
        "trying updates from {feed}, on {}",
        trying.install.display()
    );
    Ok(made(
        feed,
        keys,
        Install::at(trying.install),
        // A try's own, beside its downloads.
        Kept {
            newest: trying.downloads.with_file_name(NEWEST),
            downloads: trying.downloads,
        },
        Duration::from_secs(trying.first_check),
    ))
}

/// In a try of updating, Plays started again as this build, as it was
/// started, once it has quit, wherever it's said to start from: the try
/// goes on. (macOS opens a build that isn't an app bundle again in
/// Terminal, with the try left out.)
#[cfg(debug_assertions)]
pub(super) fn run_again(cx: &mut gpui::App, from: Option<PathBuf>) {
    #[cfg(unix)]
    {
        drop(from);
        use std::os::unix::process::CommandExt as _;

        let script = r#"while kill -0 "$0" 2>/dev/null; do sleep 0.1; done; exec "$@""#;
        let started = std::env::current_exe().and_then(|exe| {
            std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(script)
                .arg(std::process::id().to_string())
                .arg(exe)
                .args(std::env::args_os().skip(1))
                .process_group(0)
                .spawn()
        });
        match started {
            Ok(_) => cx.quit(),
            Err(err) => log::error!("can't start Plays again: {err}"),
        }
    }
    #[cfg(not(unix))]
    {
        if let Some(from) = from {
            cx.set_restart_path(from);
        }
        cx.restart();
    }
}

/// The feed's URL and its keys, as they're written.
fn parsed(feed: &str, keys: &[String]) -> Result<(Url, Keys), String> {
    let feed = Url::parse(feed).map_err(|err| format!("the feed's URL isn't one: {err}"))?;
    let keys = Keys::parse(keys.iter().map(String::as_str)).map_err(|err| err.to_string())?;
    Ok((feed, keys))
}

fn made(
    feed: Url,
    keys: Keys,
    install: Install,
    kept: Kept,
    first_check: Duration,
) -> Arc<dyn Source> {
    let config = Config {
        app: "plays".into(),
        version: super::version(),
        feed,
        keys,
        platform: updater::platform(),
        newest: kept.newest,
        downloads: kept.downloads,
    };
    let leftovers = install.clone();
    std::thread::spawn(move || leftovers.clean());
    Arc::new(Feed {
        updater: Updater::new(config),
        install,
        first_check,
        found: Mutex::new(None),
        staged: Mutex::new(None),
    })
}

impl Source for Feed {
    fn check(&self) -> Result<Option<Found>, Error> {
        let found = self.updater.check()?;
        let said = found.as_ref().map(|found| Found {
            version: found.version.clone(),
            releases: found.releases.clone(),
            size: found.size(),
        });
        *self.found.lock() = found;
        Ok(said)
    }

    fn download(
        &self,
        progress: &mut dyn FnMut(u64, u64),
        cancel: &AtomicBool,
    ) -> Result<(), Error> {
        let found = self.found.lock().clone().ok_or(Error::NothingFound)?;
        let staged = self.updater.download(
            &found,
            &self.install,
            &mut |came| progress(came.done, came.total),
            cancel,
        )?;
        *self.staged.lock() = Some(staged);
        Ok(())
    }

    fn install(&self) -> Result<(), Error> {
        let staged = self.staged.lock().take().ok_or(Error::NothingReady)?;
        Ok(staged.install()?)
    }

    fn installed_at(&self) -> PathBuf {
        self.install.path().to_owned()
    }

    fn first_check(&self) -> Duration {
        self.first_check
    }
}

#[cfg(test)]
#[path = "../tests/feed.rs"]
mod tests;
