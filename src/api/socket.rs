//! The socket that other processes use to control Plays.
//!
//! The command line runs commands and hears events over it. If Plays starts
//! while another Plays runs, it uses the socket to hand its files to the other
//! one. Both sides send JSON, one object on each line (`protocol`).
//!
//! The app answers on the socket (`server`), and [`client`] is the other end.
//! If control from the command line is off in Settings, the app accepts only
//! files.
//!
//! # One Plays at a time
//!
//! Plays takes the socket as it starts ([`start`]). If another Plays already
//! runs, the new one hands over its files and exits. A lock file beside the
//! socket says whether a Plays runs. A Plays that is too busy to answer
//! therefore still counts as running. If a Plays crashed and left its socket
//! behind, the next one takes it over.
//!
//! # Security
//!
//! The socket is a Unix socket, so nothing goes over the network. Only the
//! current user can connect to it, and only this user can change the folder
//! that holds it. Plays also checks the user of each process that connects.

pub mod client;
pub mod clock;
mod protocol;
mod server;

use std::ffi::OsString;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions, TryLockError};
use std::io;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use self::clock::Clock;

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
const LOCK_WAIT: Duration = Duration::from_secs(2);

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

/// The name of the environment variable that sets the path of the socket,
/// `PLAYS_SOCKET`.
///
/// Use it to run a second Plays separately, for example in a smoke run, and to
/// choose the Plays that the command line controls.
pub const VARIABLE: &str = "PLAYS_SOCKET";

/// Returns the path of the socket.
///
/// If `PLAYS_SOCKET` is set, this is its value. If not, it is `plays.sock` in
/// the config folder of the app on macOS, and in `$XDG_RUNTIME_DIR/plays` on
/// Linux. If Linux has no such folder, it is in the config folder too.
///
/// Returns `None` in tests and smoke runs, unless `PLAYS_SOCKET` is set. They
/// run without a socket.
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

/// The socket after Plays took it. Pass it to [`serve`] to answer on it.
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

/// The result of [`claim`].
pub enum Claimed {
    /// No other Plays runs. This one now listens on the socket.
    Ours(Listener),
    /// Another Plays runs, whether or not it answers.
    Running,
}

/// Takes the socket at `path`, unless another Plays runs there.
///
/// A Plays that runs holds a lock file, even if it does not answer. A socket
/// without that lock was left by a Plays that crashed, and this call replaces
/// it.
///
/// If the folder does not exist, it is created, and only this user can open
/// it. If it exists, it must belong to this user, and no one else can be
/// allowed to write to it. Otherwise the call returns an error.
pub fn claim(path: &Path) -> io::Result<Claimed> {
    claim_waiting(path, RUNNING_WAIT, &Clock::System)
}

/// `claim`, waiting as long as `wait` by `clock` for `RUNNING` to be let
/// go of, and for `LOCK` as `locked` does.
fn claim_waiting(path: &Path, wait: Duration, clock: &Clock) -> io::Result<Claimed> {
    made_private(folder(path))?;
    let _looking = locked(path, clock)?;
    let running = held_open(&folder(path).join(RUNNING))?;
    if !taken(&running, clock.after(wait), clock)? {
        return Ok(Claimed::Running);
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
fn locked(path: &Path, clock: &Clock) -> io::Result<File> {
    let lock = held_open(&folder(path).join(LOCK))?;
    if taken(&lock, clock.after(LOCK_WAIT), clock)? {
        return Ok(lock);
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        format!(
            "another process has held {LOCK} for {LOCK_WAIT:?}: a plays stopped with Ctrl-Z, say"
        ),
    ))
}

/// Whether `lock` was taken: tried again every `LOCK_POLL` by `clock`
/// while another holds it, until `until`.
fn taken(lock: &File, until: Instant, clock: &Clock) -> io::Result<bool> {
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(true),
            Err(TryLockError::WouldBlock) if clock.now() < until => clock.sleep(LOCK_POLL),
            Err(TryLockError::WouldBlock) => return Ok(false),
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

/// What Plays must do as it starts.
pub enum Start {
    /// Run the app.
    ///
    /// The value is the socket to listen on. It is `None` if there is no path
    /// for a socket, as in tests and smoke runs, or if the socket cannot be
    /// taken.
    Runs(Option<Listener>),
    /// Exit with this status, because the files went to a Plays that already
    /// runs. The status is 0 if it took them.
    HandedOver(u8),
}

/// Takes the socket, or hands `args` to the Plays that already runs.
///
/// `args` holds the files, folders and URLs from the command line. The other
/// Plays opens them and comes to the front. If `args` is empty, it only comes
/// to the front.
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
