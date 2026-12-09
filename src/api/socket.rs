//! The socket: one Plays runs, and the command line, or another Plays
//! started with files, reaches it here. JSON lines go over it
//! (`protocol`): a client asks Plays to run a command, as a key would,
//! lists and describes the commands, and hears events (`api::events`).
//! Nothing goes on the network: it's a Unix socket, in a folder only this
//! user can change, that only they can connect to, and only their
//! processes are answered on.
//!
//! Plays takes it as it starts (`start`), so one runs: one already
//! running, another hands it the files it was given and exits; a socket
//! left by one that crashed is taken over. Which it is, a lock beside the
//! socket says, held as long as a Plays listens (`RUNNING`), not whether
//! the socket answers: one too busy to may still be running. The app answers what comes over
//! it (`server`), with control from the command line off in Settings only
//! files handed over; `client` is the other end.

pub mod client;
mod protocol;
mod server;

use std::ffi::OsString;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions, TryLockError};
use std::io;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

pub use protocol::Heard;
pub use server::{NotListening, serve};

#[cfg(not(target_os = "linux"))]
#[path = "socket+macos.rs"]
mod os;
#[cfg(target_os = "linux")]
#[path = "socket+linux.rs"]
mod os;

/// The socket's name, in the folder `path` finds.
const NAME: &str = "plays.sock";

/// What `claim` holds while it looks, so two Plays starting at once don't
/// both take the socket.
const LOCK: &str = "plays.lock";

/// How long to wait for another Plays to let go of `LOCK`: one holds it
/// no longer than taking or removing the socket takes, but for one
/// stopped as it did, a `plays FILE` suspended with Ctrl-Z, say. Quitting,
/// or turning control from the command line on, waits no longer.
#[cfg(not(test))]
const LOCK_WAIT: Duration = Duration::from_secs(2);
#[cfg(test)]
const LOCK_WAIT: Duration = Duration::from_millis(500);

/// How often to try `LOCK` again while another holds it.
const LOCK_POLL: Duration = Duration::from_millis(10);

/// What a Plays holds as long as it listens on the socket: while it's
/// held, one runs.
const RUNNING: &str = "plays.running";

/// How long to wait for `RUNNING` to be let go of before taking a Plays to
/// run: one gone may leave it held a moment longer, by a process it was
/// starting as it went, which has a copy of all it had open till it runs
/// its program.
const RUNNING_WAIT: Duration = Duration::from_millis(100);

/// The socket's name in the folder it's bound in, aside (`Aside`): short,
/// as a socket's path has room for about a hundred bytes.
const BOUND: &str = "s";

/// How many names `Aside::made` tries, a process gone having left one.
const NAMES: usize = 4;

/// The environment variable naming a socket of Plays' own, where `path`
/// would find another: for a second Plays running apart, a smoke run's,
/// and the command line talking to either.
pub const VARIABLE: &str = "PLAYS_SOCKET";

/// Where the socket is: where `PLAYS_SOCKET` says, else in the app's
/// folder on macOS, in `$XDG_RUNTIME_DIR/plays` on Linux (the app's folder
/// if there's none). None in tests and smoke runs, unless named, as they
/// run alone, with no settings folder either.
pub fn path() -> Option<PathBuf> {
    path_named(std::env::var_os(VARIABLE))
}

/// Where the socket is, `named` there or not.
fn path_named(named: Option<OsString>) -> Option<PathBuf> {
    if let Some(named) = named.filter(|named| !named.is_empty()) {
        return Some(named.into());
    }
    if cfg!(any(test, feature = "smoke")) {
        return None;
    }
    if let Some(run) = os::runtime_dir() {
        return Some(run.join("plays").join(NAME));
    }
    dirs::config_dir().map(|dir| dir.join("plays").join(NAME))
}

/// The socket, taken: what `serve` answers on.
pub struct Listener {
    answering: Answering,
    held: Held,
}

/// The socket as it's answered on.
struct Answering {
    listener: UnixListener,
    /// The user whose processes it answers: this one.
    user: libc::uid_t,
}

impl Answering {
    /// Whether `client` is a process of the user it answers. Another's
    /// could connect only through a folder or socket opened to them.
    fn admits(&self, client: &UnixStream) -> bool {
        os::peer(client).is_ok_and(|user| user == self.user)
    }
}

/// What says the socket is this Plays': the lock it holds as long as it
/// listens, and which socket it bound, as found where it is.
struct Held {
    _running: File,
    socket: (u64, u64),
}

/// What `claim` found.
pub enum Claimed {
    /// No Plays answered there: this one listens now.
    Ours(Listener),
    /// Another Plays answers there.
    Running,
}

/// Take the socket at `path`, unless a Plays runs there, answering or
/// not, one holding `RUNNING` past `RUNNING_WAIT`: a socket there with
/// none running was left by one that crashed, and it's taken over. Its folder is made if it isn't there, open to this
/// user only, and one there already must be theirs; the socket is theirs
/// only before it's there (`bound`).
pub fn claim(path: &Path) -> io::Result<Claimed> {
    claim_waiting(path, RUNNING_WAIT)
}

/// `claim`, waiting as long as `wait` for `RUNNING` to be let go of.
fn claim_waiting(path: &Path, wait: Duration) -> io::Result<Claimed> {
    made_private(folder(path))?;
    let _looking = locked(path)?;
    let running = held_open(&folder(path).join(RUNNING))?;
    let until = Instant::now() + wait;
    loop {
        match running.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) if Instant::now() < until => thread::sleep(LOCK_POLL),
            Err(TryLockError::WouldBlock) => return Ok(Claimed::Running),
            Err(TryLockError::Error(err)) => return Err(err),
        }
    }
    if fs::symlink_metadata(path).is_ok() {
        log::info!("taking over the socket a Plays left: {}", path.display());
        remove(path)?;
    }
    let listener = bound(path)?;
    let found = fs::symlink_metadata(path)?;
    Ok(Claimed::Ours(Listener {
        answering: Answering {
            listener,
            user: this_user(),
        },
        held: Held {
            _running: running,
            socket: (found.dev(), found.ino()),
        },
    }))
}

/// A socket bound at `path`, this user's alone before another could reach
/// it: bound aside, made theirs only there, then linked into place, which
/// takes nothing there already (`AlreadyExists`).
fn bound(path: &Path) -> io::Result<UnixListener> {
    let aside = Aside::made(folder(path))?;
    let bound = aside.0.join(BOUND);
    let listener = UnixListener::bind(&bound)?;
    fs::set_permissions(&bound, Permissions::from_mode(0o600))?;
    fs::hard_link(&bound, path)?;
    Ok(listener)
}

/// A folder beside the socket that only this user can open, the socket
/// bound in it first. Removed, with the socket's name in it, as it's
/// dropped.
struct Aside(PathBuf);

impl Aside {
    /// Make one in `folder`, under a name of this process's and call's
    /// own.
    fn made(folder: &Path) -> io::Result<Self> {
        static MADE: AtomicU64 = AtomicU64::new(0);
        Self::made_as(folder, || {
            let made = MADE.fetch_add(1, Ordering::Relaxed);
            format!(".{}.{made}", std::process::id())
        })
    }

    /// Make one in `folder`, under the name `name` gives, another if it's
    /// taken, a few times at most.
    fn made_as(folder: &Path, mut name: impl FnMut() -> String) -> io::Result<Self> {
        for _ in 0..NAMES {
            let aside = folder.join(name());
            match DirBuilder::new().mode(0o700).create(&aside) {
                Ok(()) => return Ok(Self(aside)),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
                Err(err) => return Err(err),
            }
        }
        Err(io::Error::other(format!(
            "no name free in {} to bind the socket under",
            folder.display()
        )))
    }
}

impl Drop for Aside {
    fn drop(&mut self) {
        fs::remove_file(self.0.join(BOUND)).ok();
        fs::remove_dir(&self.0).ok();
    }
}

/// The user this Plays runs as.
fn this_user() -> libc::uid_t {
    // SAFETY: geteuid has no preconditions and can't fail.
    unsafe { libc::geteuid() }
}

/// The folder the socket at `path` is in.
fn folder(path: &Path) -> &Path {
    path.parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// Make `folder`, if it isn't there, open to this user only. One there
/// already must be theirs, and no one else may write in it: else another
/// could put what they like where the socket goes. Others may look in it,
/// as in the app's folder, which holds the socket on macOS. A link isn't
/// followed: where it goes, whoever made it could change.
fn made_private(folder: &Path) -> io::Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    let found = fs::symlink_metadata(folder)?;
    let theirs = found.is_dir() && found.uid() == this_user();
    if !theirs || found.permissions().mode() & 0o022 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} isn't this user's alone", folder.display()),
        ));
    }
    Ok(())
}

/// The lock beside the socket at `path`, taken: while it's held, no other
/// Plays takes or removes the socket. Another holding it longer than
/// `LOCK_WAIT` is waited for no longer (`TimedOut`).
fn locked(path: &Path) -> io::Result<File> {
    let lock = held_open(&folder(path).join(LOCK))?;
    let until = Instant::now() + LOCK_WAIT;
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(TryLockError::WouldBlock) if Instant::now() < until => thread::sleep(LOCK_POLL),
            Err(TryLockError::WouldBlock) => {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!(
                        "another process has held {LOCK} for {LOCK_WAIT:?}: a plays stopped \
                         with Ctrl-Z, say"
                    ),
                ));
            }
            Err(TryLockError::Error(err)) => return Err(err),
        }
    }
}

/// The lock at `path`, made if it isn't there, to take: opened as it is,
/// never through a link, nor emptied.
fn held_open(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

/// Remove the socket at `path`, if it's there; anything else there stays.
fn remove(path: &Path) -> io::Result<()> {
    remove_if(path, |_| true)
}

/// Remove the socket at `path` if it's the one `held` says this Plays
/// bound, not another's since put there; anything else there stays.
fn remove_held(path: &Path, held: &Held) -> io::Result<()> {
    remove_if(path, |found| (found.dev(), found.ino()) == held.socket)
}

/// Remove the socket at `path`, if it's there and `ours`; anything else
/// there stays.
fn remove_if(path: &Path, ours: impl FnOnce(&fs::Metadata) -> bool) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(found) if found.file_type().is_socket() && !ours(&found) => {
            log::debug!("leaving the socket another put at {}", path.display());
            Ok(())
        }
        Ok(found) if found.file_type().is_socket() => fs::remove_file(path),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} isn't a socket", path.display()),
        )),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

/// How Plays starts.
pub enum Start {
    /// This one runs: listening on the socket, or without one if it has
    /// none (tests, smoke runs) or can't take it.
    Runs(Option<Listener>),
    /// Another runs, and was handed what this one was given: this one exits
    /// with the status.
    HandedOver(u8),
}

/// Take the socket, or, if another Plays runs, hand it `args` (files,
/// folders and URLs, as given on the command line): it opens them, or with
/// none comes to the front.
pub fn start(args: &[OsString]) -> Start {
    start_at(path(), args)
}

/// `start`, with the socket at `path`, if there's one.
fn start_at(path: Option<PathBuf>, args: &[OsString]) -> Start {
    let Some(path) = path else {
        return Start::Runs(None);
    };
    match claim(&path) {
        Ok(Claimed::Ours(listener)) => Start::Runs(Some(listener)),
        Ok(Claimed::Running) => match client::hand_over(&path, args) {
            Ok(()) => Start::HandedOver(0),
            Err(err) => {
                eprintln!("plays: {err}");
                Start::HandedOver(err.exit_status())
            }
        },
        Err(err) => {
            log::warn!("running without a socket, {}: {err}", path.display());
            Start::Runs(None)
        }
    }
}

#[cfg(test)]
#[path = "tests/socket.rs"]
pub(crate) mod tests;
