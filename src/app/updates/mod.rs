//! Updates of the app.
//!
//! Plays checks its feed one minute after the start and then once a day, if
//! Settings → About allows it. The user can also start a check. If there is a
//! new version, Plays downloads it in the background. The download is a delta,
//! which has only the differences from this version, if the feed offers one.
//! The update is installed when Plays restarts for it or quits.
//!
//! `resources/updates.json` has the URL of the feed and its public keys
//! (`feed`). Without a feed, updates are off.
//!
//! When an update is ready, a note says so, with the buttons Dismiss and
//! Restart Now. It is above the focused block, or at the top of an empty
//! window. It stays until the user dismisses it or the update is installed. If
//! the settings hide notes, it does not show.
//!
//! macOS runs a downloaded app from a temporary copy until the user moves the
//! app. Plays cannot update such a copy. It then offers to move itself to the
//! Applications folder, in a note and in About (`moving`).

mod feed;
mod moving;

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui::{App, BorrowAppContext, Global};
use updater::{Release, Version};

use crate::settings::Settings;
pub use moving::Moving;

/// The time between the start of Plays and the first check.
pub const FIRST_CHECK_DELAY: Duration = Duration::from_secs(60);
/// The shortest time between two automatic checks.
pub const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// The time between two looks at whether the next check is due.
///
/// This is shorter than [`CHECK_INTERVAL`], so that a check soon follows if the
/// computer slept when it was due.
pub const POLL_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// A version in the feed that is newer than this one.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub version: Version,
    /// Every release since this version, starting with the newest. The release
    /// notes are in Markdown.
    pub releases: Vec<Release>,
    /// The size of the download in bytes.
    pub size: u64,
}

/// The reason that a check, a download or an installation failed.
#[derive(Debug)]
pub enum Error {
    Updater(updater::Error),
    /// A download started before a check found a new version.
    NothingFound,
    /// An installation started before a download was ready.
    NothingReady,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Updater(err) => write!(f, "can't update: {err}"),
            Self::NothingFound => f.write_str("nothing was found to download"),
            Self::NothingReady => f.write_str("nothing is ready to install"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Updater(err) => Some(err),
            Self::NothingFound | Self::NothingReady => None,
        }
    }
}

impl From<updater::Error> for Error {
    fn from(err: updater::Error) -> Self {
        Self::Updater(err)
    }
}

/// A source of updates: the feed, or a replacement in a test.
///
/// `check` and `download` can take a while, so they run outside the main
/// thread.
pub trait Source: Send + Sync + 'static {
    /// Checks for a newer version, and returns `None` if there is none.
    fn check(&self) -> Result<Option<Found>, Error>;
    /// Downloads the version from the last [`check`](Self::check), and
    /// prepares it beside the installed app.
    ///
    /// `progress` receives the number of downloaded bytes and the total
    /// number. The download stops when `cancel` becomes `true`.
    fn download(
        &self,
        progress: &mut dyn FnMut(u64, u64),
        cancel: &AtomicBool,
    ) -> Result<(), Error>;
    /// Replaces the installed app with the version that
    /// [`download`](Self::download) prepared. This is quick, because it only
    /// renames files.
    fn install(&self) -> Result<(), Error>;
    /// Returns the path of the installed app, for the restart.
    fn installed_at(&self) -> PathBuf;
    /// Returns the time between the start of Plays and the first check. The
    /// default is [`FIRST_CHECK_DELAY`].
    fn first_check(&self) -> Duration {
        FIRST_CHECK_DELAY
    }
}

/// The state of the updates.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Plays does not update itself here, for this reason.
    Off(String),
    /// There was no check yet.
    Idle,
    Checking,
    UpToDate,
    Downloading {
        found: Found,
        done: u64,
    },
    /// The update is downloaded. It is installed when Plays restarts or quits.
    Ready(Found),
    /// The update is installed. It runs after the next start of Plays.
    Installed(Found),
    /// A check, a download or an installation failed, for this reason.
    Failed(String),
}

impl State {
    /// Returns the version that is being downloaded, is ready or is installed,
    /// or `None` in any other state.
    pub fn found(&self) -> Option<&Found> {
        match self {
            Self::Downloading { found, .. } | Self::Ready(found) | Self::Installed(found) => {
                Some(found)
            }
            _ => None,
        }
    }

    /// Whether a check may start: none is under way, and nothing found
    /// waits to be installed.
    fn may_check(&self) -> bool {
        matches!(self, Self::Idle | Self::UpToDate | Self::Failed(_))
    }
}

/// The updates of the app, as a global.
pub struct Updates {
    source: Option<Arc<dyn Source>>,
    state: State,
    /// When it last checked, by the executor's clock.
    checked: Option<Instant>,
    cancel: Arc<AtomicBool>,
    /// How Plays starts again, from where it's given: its own way, or a
    /// test's.
    restart: fn(&mut App, Option<PathBuf>),
    /// The version whose note saying it's ready was dismissed.
    dismissed: Option<Version>,
    /// Plays where it was downloaded, offered to move to Applications.
    moving: Option<Moving>,
    /// Whether the note offering to move it was put away.
    not_now: bool,
}

/// The content of a note about updates.
///
/// Either an update is ready, or Plays cannot update itself because it still
/// runs from where it was downloaded.
#[derive(Clone, Debug, PartialEq)]
pub enum Notice {
    Ready(Found),
    Downloaded,
}

impl Global for Updates {}

/// Returns the version of this build of Plays.
pub fn version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("Plays' version is one")
}

/// Starts the updates from the feed.
///
/// If Plays cannot update itself here, the state is [`State::Off`] with the
/// reason. If it still runs from where it was downloaded, it offers to move
/// itself.
pub fn start(cx: &mut App) {
    #[cfg(debug_assertions)]
    if let Some(trying) = feed::trying() {
        start_with(trying, feed::run_again, cx);
        return;
    }
    let source = feed::open();
    let downloaded = matches!(source, Err(feed::Off::Downloaded(_)));
    start_with(source.map_err(feed::Off::why), restart_from, cx);
    if downloaded && let Some(moving) = moving::offered() {
        offer_move(moving, cx);
    }
}

/// Plays started again, from `from` where it's given.
fn restart_from(cx: &mut App, from: Option<PathBuf>) {
    if let Some(from) = from {
        cx.set_restart_path(from);
    }
    cx.restart();
}

/// Updates from `source`, or off for why it isn't one; started again with
/// `restart`.
pub(crate) fn start_with(
    source: Result<Arc<dyn Source>, String>,
    restart: fn(&mut App, Option<PathBuf>),
    cx: &mut App,
) {
    let (source, state) = match source {
        Ok(source) => (Some(source), State::Idle),
        Err(why) => (None, State::Off(why)),
    };
    let first_check = source.as_ref().map(|source| source.first_check());
    cx.set_global(Updates {
        source,
        state,
        checked: None,
        cancel: Arc::default(),
        restart,
        dismissed: None,
        moving: None,
        not_now: false,
    });
    let Some(first_check) = first_check else {
        return;
    };
    cx.spawn(async move |cx| {
        cx.background_executor().timer(first_check).await;
        loop {
            if cx
                .update(|cx| {
                    if due(cx) {
                        check(cx)
                    }
                })
                .is_err()
            {
                return;
            }
            cx.background_executor().timer(POLL_INTERVAL).await;
        }
    })
    .detach();
    cx.on_app_quit(|cx| {
        install_on_quit(cx);
        async {}
    })
    .detach();
}

/// Returns the current state of the updates.
pub fn state(cx: &App) -> State {
    cx.try_global::<Updates>().map_or_else(
        || State::Off("this build of Plays doesn't update itself".into()),
        |updates| updates.state.clone(),
    )
}

/// Whether Settings have Plays check by itself, and it's a day since the
/// last check.
fn due(cx: &App) -> bool {
    let updates = cx.global::<Updates>();
    let now = ui::now(cx);
    cx.global::<Settings>().check_for_updates
        && updates.state.may_check()
        && updates
            .checked
            .is_none_or(|checked| now.duration_since(checked) >= CHECK_INTERVAL)
}

/// Starts a check for an update, and downloads the update if there is one.
///
/// It does nothing if a check or a download is in progress, or if an update is
/// ready or installed.
pub fn check(cx: &mut App) {
    let Some(updates) = cx.try_global::<Updates>() else {
        return;
    };
    let Some(source) = updates.source.clone().filter(|_| updates.state.may_check()) else {
        return;
    };
    let cancel = Arc::clone(&updates.cancel);
    let now = ui::now(cx);
    set(cx, |updates| {
        updates.state = State::Checking;
        updates.checked = Some(now);
    });
    let checking = cx.background_executor().spawn({
        let source = Arc::clone(&source);
        async move { source.check() }
    });
    cx.spawn(async move |cx| {
        let found = match checking.await {
            Ok(Some(found)) => found,
            Ok(None) => {
                cx.update(|cx| set(cx, |updates| updates.state = State::UpToDate))
                    .ok();
                return;
            }
            Err(why) => {
                cx.update(|cx| fail(why.to_string(), cx)).ok();
                return;
            }
        };
        let downloading = State::Downloading {
            found: found.clone(),
            done: 0,
        };
        cx.update(|cx| set(cx, |updates| updates.state = downloading))
            .ok();
        let (told, mut progress) = mpsc::unbounded();
        let downloaded = cx.background_executor().spawn(async move {
            let mut percent = None;
            let mut tell = |done: u64, total: u64| {
                // Each percent, not each read.
                let now = done.saturating_mul(100).checked_div(total);
                if now != percent {
                    percent = now;
                    told.unbounded_send(done).ok();
                }
            };
            source.download(&mut tell, &cancel)
        });
        while let Some(done) = progress.next().await {
            let came = |updates: &mut Updates| {
                if let State::Downloading { done: was, .. } = &mut updates.state {
                    *was = done;
                }
            };
            if cx.update(|cx| set(cx, came)).is_err() {
                return;
            }
        }
        let downloaded = downloaded.await;
        cx.update(|cx| match downloaded {
            Ok(()) => set(cx, |updates| updates.state = State::Ready(found)),
            Err(why) => fail(why.to_string(), cx),
        })
        .ok();
    })
    .detach();
}

/// Returns the note to show about updates.
///
/// Returns `None` if there is nothing to say, if the user dismissed the note,
/// or if the settings hide notes.
pub fn notice(cx: &App) -> Option<Notice> {
    if !cx.global::<Settings>().over_video.notes {
        return None;
    }
    let updates = cx.try_global::<Updates>()?;
    match &updates.state {
        State::Ready(found) if updates.dismissed.as_ref() != Some(&found.version) => {
            Some(Notice::Ready(found.clone()))
        }
        _ if updates.moving.is_some() && !updates.not_now => Some(Notice::Downloaded),
        _ => None,
    }
}

/// Hides the current note in every window.
///
/// The note about a ready update stays hidden for this version. The offer to
/// move Plays stays hidden until the next start. About still shows both.
pub fn dismiss(cx: &mut App) {
    set(cx, |updates| {
        updates.dismissed = updates.state.found().map(|found| found.version.clone());
        updates.not_now = true;
    });
}

/// Offer to move Plays from where it was downloaded, `moving`.
pub(crate) fn offer_move(moving: Moving, cx: &mut App) {
    set(cx, |updates| updates.moving = Some(moving));
}

/// Returns `true` if Plays offers to move itself to the Applications folder.
pub fn offers_move(cx: &App) -> bool {
    cx.try_global::<Updates>()
        .is_some_and(|updates| updates.moving.is_some())
}

/// Moves Plays from where it was downloaded to the Applications folder, and
/// starts it again from there.
///
/// The move runs in the background, because it can be a copy. If it fails, the
/// state becomes [`State::Off`] with the reason, which About shows, and the
/// offer returns.
pub fn move_to_applications(cx: &mut App) {
    let Some(updates) = cx.try_global::<Updates>() else {
        return;
    };
    let restart = updates.restart;
    let Some(moving) = updates.moving.clone() else {
        log::warn!("Plays isn't where it was downloaded");
        return;
    };
    // Not offered again while it's moved.
    set(cx, |updates| updates.moving = None);
    let going = cx
        .background_executor()
        .spawn(async move { (moving.move_app(), moving) });
    cx.spawn(async move |cx| {
        let (gone, moving) = going.await;
        cx.update(|cx| match gone {
            Ok(to) => {
                log::info!("moved Plays to {}", to.display());
                restart(cx, Some(to));
            }
            Err(err) => {
                let why = format!("it can't be moved to Applications: {err}");
                log::warn!("{why}");
                set(cx, |updates| {
                    updates.state = State::Off(why);
                    updates.moving = Some(moving);
                });
            }
        })
        .ok();
    })
    .detach();
}

/// Installs the update that is ready, and restarts Plays.
///
/// # Errors
///
/// Returns the reason if no update is ready or the installation fails. Plays
/// then continues to run.
pub fn restart(cx: &mut App) -> Result<(), String> {
    match state(cx) {
        State::Ready(_) => install(cx)?,
        State::Installed(_) => {}
        _ => return Err("no update is ready to install".into()),
    }
    let updates = cx.global::<Updates>();
    let restart = updates.restart;
    let installed_at = updates.source.as_ref().map(|source| source.installed_at());
    // macOS opens the app bundle again, wherever it was started from.
    restart(cx, installed_at.filter(|_| !cfg!(target_os = "macos")));
    Ok(())
}

/// Swap the update that's ready in for the install.
fn install(cx: &mut App) -> Result<(), String> {
    let updates = cx.global::<Updates>();
    let (Some(source), State::Ready(found)) = (updates.source.clone(), updates.state.clone())
    else {
        return Err("no update is ready to install".into());
    };
    match source.install() {
        Ok(()) => {
            log::info!("installed Plays {}", found.version);
            set(cx, |updates| updates.state = State::Installed(found));
            Ok(())
        }
        Err(why) => {
            let why = why.to_string();
            fail(why.clone(), cx);
            Err(why)
        }
    }
}

/// As Plays quits: a download stopped, and an update that's ready swapped
/// in, for Plays to run once it starts again.
fn install_on_quit(cx: &mut App) {
    let updates = cx.global::<Updates>();
    updates.cancel.store(true, Ordering::Relaxed);
    if matches!(updates.state, State::Ready(_))
        && let Err(why) = install(cx)
    {
        log::warn!("{why}");
    }
}

fn fail(why: String, cx: &mut App) {
    log::warn!("{why}");
    set(cx, |updates| updates.state = State::Failed(why));
}

/// `change` made to updating, and the windows that show it drawn again.
fn set(cx: &mut App, change: impl FnOnce(&mut Updates)) {
    cx.update_global::<Updates, _>(|updates, _| change(updates));
    cx.refresh_windows();
}

#[cfg(test)]
#[path = "../tests/updates.rs"]
mod tests;
