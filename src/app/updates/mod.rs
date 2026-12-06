//! Updates: Plays checks its feed a minute after it starts and once a day
//! while Settings → About says to, or when asked; downloads what it finds
//! in the background, as a delta from this version where the feed has
//! one; and swaps it in as Plays restarts for it, or quits.
//!
//! The feed's URL and the keys it's signed with are in
//! `resources/updates.json` (`feed`); with no feed there, updates are off.
//! An update ready is said in a note over the block keys go to, or at the
//! top of an empty window, with Dismiss and Restart Now: it stays until
//! it's dismissed or installed, and none shows where notes are hidden.
//!
//! Plays opened where it was downloaded, which macOS runs from a copy of
//! its own and Plays can't update, offers to move itself to Applications
//! in a note of its own, and in About.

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

/// How long after starting Plays first checks.
pub const FIRST_CHECK: Duration = Duration::from_secs(60);
/// How long after a check the next is.
pub const EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// How often it looks whether the next check is due: a computer asleep
/// past it checks soon after it wakes.
pub const LOOK_EVERY: Duration = Duration::from_secs(60 * 60);

/// A version newer than this one, which the feed has an update to.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub version: Version,
    /// Each release since this one, newest first, its notes in Markdown.
    pub releases: Vec<Release>,
    /// How many bytes it takes to download.
    pub size: u64,
}

/// Why a source couldn't check, download or install.
#[derive(Debug)]
pub enum Error {
    Updater(updater::Error),
    /// Asked to download with nothing found to.
    NothingFound,
    /// Asked to install with nothing ready to.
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

/// Where updates come from: the feed, or a test's. Each but `install` runs
/// off the main thread, and may take a while.
pub trait Source: Send + Sync + 'static {
    /// The newer version the feed has, if it has one.
    fn check(&self) -> Result<Option<Found>, Error>;
    /// What `check` found last, downloaded and put together beside the
    /// install; `progress` told how many of how many bytes have come.
    fn download(
        &self,
        progress: &mut dyn FnMut(u64, u64),
        cancel: &AtomicBool,
    ) -> Result<(), Error>;
    /// What `download` put together swapped in for the install: quick, as
    /// it's a rename.
    fn install(&self) -> Result<(), Error>;
    /// Where Plays is installed, to start again from.
    fn installed_at(&self) -> PathBuf;
    /// How long after starting Plays first checks.
    fn first_check(&self) -> Duration {
        FIRST_CHECK
    }
}

/// Where updating is.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Plays doesn't update itself here: why.
    Off(String),
    /// Not checked yet.
    Idle,
    Checking,
    UpToDate,
    Downloading {
        found: Found,
        done: u64,
    },
    /// Put together beside the install, to swap in as Plays restarts or
    /// quits.
    Ready(Found),
    /// Swapped in: Plays runs it once it starts again.
    Installed(Found),
    /// Why it couldn't check, download or install.
    Failed(String),
}

impl State {
    /// The update found, if there's one.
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

/// Updating, which the app keeps.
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

/// What a note says of updating: an update ready, or that Plays can't
/// update itself where it was downloaded.
#[derive(Clone, Debug, PartialEq)]
pub enum Notice {
    Ready(Found),
    Downloaded,
}

impl Global for Updates {}

/// This version of Plays.
pub fn version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("Plays' version is one")
}

/// Updates from the feed, if Plays has one and updates itself here.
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
            cx.background_executor().timer(LOOK_EVERY).await;
        }
    })
    .detach();
    cx.on_app_quit(|cx| {
        install_on_quit(cx);
        async {}
    })
    .detach();
}

/// Where updating is now.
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
    let now = cx.background_executor().now();
    cx.global::<Settings>().check_for_updates
        && updates.state.may_check()
        && updates
            .checked
            .is_none_or(|checked| now.duration_since(checked) >= EVERY)
}

/// Check for an update, and download it if there's one, unless a check is
/// under way or an update waits to be installed.
pub fn check(cx: &mut App) {
    let Some(updates) = cx.try_global::<Updates>() else {
        return;
    };
    let Some(source) = updates.source.clone().filter(|_| updates.state.may_check()) else {
        return;
    };
    let cancel = Arc::clone(&updates.cancel);
    let now = cx.background_executor().now();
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

/// What a note says of updating, if it isn't put away: none where notes
/// are hidden.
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

/// The note put away, in every window: the update ready's, or the offer to
/// move Plays, till it starts again. About still says it.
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

/// Whether Plays offers to move itself to Applications.
pub fn offers_move(cx: &App) -> bool {
    cx.try_global::<Updates>()
        .is_some_and(|updates| updates.moving.is_some())
}

/// Move Plays from where it was downloaded to Applications, off the main
/// thread, as it may be copied, and start it again from there, where it
/// updates itself; About says why, if it can't.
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
        .spawn(async move { (moving.go(), moving) });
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

/// Install the update that's ready, and start Plays again to run it.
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
