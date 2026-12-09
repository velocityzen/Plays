//! The app's own files, settings and where files were left: the folder
//! they are kept in, and writing them, for its user alone.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use gpui::{App, BackgroundExecutor, Global};
use parking_lot::Mutex;

/// The folder the app keeps its files in: `plays` in the system's config
/// folder. Tests and smoke runs have none, so they never read or write the
/// real files, unless a test gives a folder of its own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Folder(Option<PathBuf>);

impl Global for Folder {}

impl Folder {
    /// The app's: none in tests and smoke runs.
    pub fn app() -> Self {
        if cfg!(any(test, feature = "smoke")) {
            return Self(None);
        }
        Self(dirs::config_dir().map(|dir| dir.join("plays")))
    }

    /// A folder of a test's own, named for it: see `test_folder`.
    #[cfg(test)]
    pub fn for_test(name: &str) -> Self {
        Self(Some(test_folder(name)))
    }

    /// The folder set for the app, or else the app's.
    pub fn of(cx: &App) -> Self {
        cx.try_global::<Self>().cloned().unwrap_or_else(Self::app)
    }

    /// Where the file `name` is kept.
    pub fn file(&self, name: &str) -> Option<PathBuf> {
        self.0.as_ref().map(|dir| dir.join(name))
    }
}

/// How many files this process has begun to write, each beside its own
/// under a name of its own.
static WRITES: AtomicU64 = AtomicU64::new(0);

/// Write `contents` to `path`, making its folder if need be. It goes to a
/// file beside it first, of this write's own, on the disk before it takes
/// the name, so a crash or losing power midway leaves the file as it was
/// rather than half written, and another writing it at once, another
/// Plays too, writes its own whole. A link is written through, to the
/// file it names, and stays a link, as settings kept with dotfiles are.
/// The file's readable and writable by its owner alone, one that wasn't
/// before too: what the app keeps is the user's, what they watched and
/// where, and what pairing with a TV leaves, and on Linux the folder it's
/// kept in is often reachable by others.
pub fn write_whole(path: &Path, contents: &[u8]) -> io::Result<()> {
    if let Some(folder) = folder_of(path) {
        fs::create_dir_all(folder)?;
    }
    let path = through_link(path);
    write_by_way_of(&path, &beside(&path), contents)
}

/// Write `contents` to `path` by way of `beside`, as `write_whole` does.
fn write_by_way_of(path: &Path, beside: &Path, contents: &[u8]) -> io::Result<()> {
    // Only one left by a crash of a process that had this one's number;
    // it keeps the permissions it was made with.
    let _ = fs::remove_file(beside);
    let written = create(beside).and_then(|mut file| {
        file.write_all(contents)?;
        file.sync_all()
    });
    if let Err(err) = written.and_then(|()| fs::rename(beside, path)) {
        let _ = fs::remove_file(beside);
        return Err(err);
    }
    // The new name on the disk too; not every system can say so.
    if let Some(folder) = folder_of(path) {
        let _ = File::open(folder).and_then(|folder| folder.sync_all());
    }
    Ok(())
}

/// The folder `path` is in, if it names one.
fn folder_of(path: &Path) -> Option<&Path> {
    path.parent()
        .filter(|folder| !folder.as_os_str().is_empty())
}

/// What writing `path` writes: the file a link there names, or, with no
/// link there, or one naming nothing, `path` itself.
fn through_link(path: &Path) -> PathBuf {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
        }
        _ => path.to_owned(),
    }
}

/// Where a write of `path` goes first: beside it, hidden, named for this
/// process and this write, `.NAME.PID.N.tmp`.
fn beside(path: &Path) -> PathBuf {
    let write = WRITES.fetch_add(1, Ordering::Relaxed);
    let own = format!(".{}.{write}.tmp", std::process::id());
    match path.file_name() {
        Some(name) => {
            let mut hidden = OsString::from(".");
            hidden.push(name);
            hidden.push(own);
            path.with_file_name(hidden)
        }
        None => with_suffix(path, &own),
    }
}

/// The app's files saved as it runs, written off the UI thread, as a full
/// flush can take tens of milliseconds: one at a time, and only what's
/// last to be done to each, so none is written over by older contents,
/// or put back once it's removed. Once the app quits, what's waiting
/// written (`write_waiting`), what's saved after is written at once, as
/// nothing waits for what's written off the UI thread then.
#[derive(Clone, Default)]
struct Writer(Arc<Waiting>);

/// What's to be done to one of the app's files.
enum Pending {
    /// Written whole, with these contents.
    Write(Vec<u8>),
    Remove,
}

#[derive(Default)]
struct Waiting {
    /// What's to be done, by path.
    files: Mutex<HashMap<PathBuf, Pending>>,
    /// Held while writing.
    writing: Mutex<()>,
    /// The app has quit, what was waiting written.
    quit: AtomicBool,
}

impl Global for Writer {}

impl Writer {
    /// Write `contents` to `path`, after anything under way, with what's
    /// waiting, in place of what was waiting to be written to it.
    fn write_now(&self, path: PathBuf, contents: Vec<u8>) {
        self.0.files.lock().insert(path, Pending::Write(contents));
        self.write();
    }

    /// Do what's waiting, after anything under way.
    fn write(&self) {
        let _writing = self.0.writing.lock();
        let files = std::mem::take(&mut *self.0.files.lock());
        for (path, pending) in files {
            let (done, doing) = match pending {
                Pending::Write(contents) => (write_whole(&path, &contents), "save"),
                Pending::Remove => (remove(&path), "remove"),
            };
            if let Err(err) = done {
                log::warn!("could not {doing} {}: {err}", path.display());
            }
        }
    }
}

/// Saving the app's files off the UI thread, from any thread: as
/// `write_soon` does, and `remove_soon`.
#[derive(Clone)]
pub struct Saver {
    writer: Writer,
    executor: BackgroundExecutor,
}

impl Saver {
    /// The app's: what it saves is written as it quits, if not before.
    pub fn of(cx: &mut App) -> Self {
        if !cx.has_global::<Writer>() {
            cx.set_global(Writer::default());
            cx.on_app_quit(|cx| {
                write_waiting(cx);
                async {}
            })
            .detach();
        }
        Self {
            writer: cx.global::<Writer>().clone(),
            executor: cx.background_executor().clone(),
        }
    }

    /// Write `contents` to `path` as `write_whole` does, soon.
    pub fn write_soon(&self, path: PathBuf, contents: Vec<u8>) {
        self.soon(path, Pending::Write(contents));
    }

    /// Write `contents` to `path` as `write_whole` does, now, after any
    /// write under way, in place of what was waiting to be written to it,
    /// which, written after, would write over it.
    pub fn write_now(&self, path: PathBuf, contents: Vec<u8>) {
        self.writer.write_now(path, contents);
    }

    /// Remove the file at `path` soon, after any write under way, and
    /// what's waiting to be written to it.
    pub fn remove_soon(&self, path: PathBuf) {
        self.soon(path, Pending::Remove);
    }

    /// Do `pending` to `path` soon, in place of what was waiting to be
    /// done to it; at once, once the app has quit.
    fn soon(&self, path: PathBuf, pending: Pending) {
        self.writer.0.files.lock().insert(path, pending);
        if self.writer.0.quit.load(Ordering::SeqCst) {
            return self.writer.write();
        }
        let writer = self.writer.clone();
        self.executor.spawn(async move { writer.write() }).detach();
    }
}

/// Write `contents` to `path` as `write_whole` does, soon, off the UI
/// thread: for the app's files saved as it runs, such as where files were
/// left.
pub fn write_soon(path: PathBuf, contents: Vec<u8>, cx: &mut App) {
    Saver::of(cx).write_soon(path, contents);
}

/// Write `contents` to `path` as `write_whole` does, now, on this thread,
/// in place of what was waiting to be written to it.
pub fn write_now(path: PathBuf, contents: Vec<u8>, cx: &mut App) {
    Saver::of(cx).write_now(path, contents);
}

/// Remove the file at `path`, soon, off the UI thread, and what's waiting
/// to be written to it.
pub fn remove_soon(path: PathBuf, cx: &mut App) {
    Saver::of(cx).remove_soon(path);
}

/// Write now what's waiting to be written, as the app quits, and what's
/// saved from then on at once.
pub fn write_waiting(cx: &mut App) {
    let writer = cx.default_global::<Writer>();
    writer.0.quit.store(true, Ordering::SeqCst);
    writer.write();
}

/// Remove the file at `path`, there or not.
fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

/// A new file at `path`, for its owner alone.
fn create(path: &Path) -> io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// What the app's file at `path` holds, or `None` if there's none there.
/// One that's there but can't be read is moved aside, as `NAME.bad`, so
/// what's saved in its place doesn't lose it: `None` too.
pub fn read_or_set_aside(path: &Path) -> Option<Vec<u8>> {
    match fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => {
            let aside = with_suffix(path, ".bad");
            match fs::rename(path, &aside) {
                Ok(()) => log::warn!(
                    "{}: {err}; it's kept as {}",
                    path.display(),
                    aside.display()
                ),
                Err(moving) => log::warn!(
                    "{}: {err}; it couldn't be kept as {}: {moving}",
                    path.display(),
                    aside.display()
                ),
            }
            None
        }
    }
}

/// `bytes`, read from the app's file at `path` and not taken whole, as
/// `wrong` says, kept beside it as `NAME.bad`: saving over it would lose
/// what wasn't.
pub fn keep_aside(path: &Path, bytes: &[u8], wrong: &str) {
    let aside = with_suffix(path, ".bad");
    log::warn!(
        "{}: {wrong}; it's kept as {}",
        path.display(),
        aside.display()
    );
    if let Err(err) = write_whole(&aside, bytes) {
        log::warn!("could not keep {}: {err}", aside.display());
    }
}

/// `path` with `suffix` after its whole name: `settings.json.bad`.
pub fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// A file's name, or its whole path without one.
pub fn name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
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

/// The path `address` names.
pub fn addressed(address: &str) -> PathBuf {
    match url::Url::parse(address) {
        Ok(url) if url.scheme() == "file" => url.to_file_path().unwrap_or_else(|()| address.into()),
        _ => address.into(),
    }
}

/// `path` as it's shown, the home folder shortened to `~`.
pub fn shown(path: &Path) -> String {
    shown_from(path, dirs::home_dir().as_deref())
}

fn shown_from(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest == Path::new("") => "~".to_owned(),
        Some(rest) => Path::new("~").join(rest).display().to_string(),
        None => path.display().to_string(),
    }
}

/// `path` in full, as `shown` shortens it the other way: `~` the home
/// folder, and a relative one from the folder this runs in.
pub fn full(path: &Path) -> PathBuf {
    full_from(path, dirs::home_dir().as_deref())
}

fn full_from(path: &Path, home: Option<&Path>) -> PathBuf {
    let path = match (path.strip_prefix("~"), home) {
        (Ok(rest), Some(home)) if rest == Path::new("") => home.to_owned(),
        (Ok(rest), Some(home)) => home.join(rest),
        _ => path.to_owned(),
    };
    std::path::absolute(&path).unwrap_or(path)
}

/// A folder of a test's own: `name` and the process's id in `plays-tests`
/// in the temp folder, with nothing in it yet. Nothing is left there
/// either: it goes, with all the test put in it, as the test ends.
#[cfg(test)]
pub fn test_folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir()
        .join("plays-tests")
        .join(format!("{name}-{}", std::process::id()));
    gone_as_test_ends(folder)
}

/// Who may do what with the file at `path`, as its permission bits say.
#[cfg(all(test, unix))]
pub fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// Whether a file's permissions keep this process out: not when it's root,
/// which goes anywhere. A test that needs them says so where they don't.
#[cfg(test)]
pub fn permissions_hold_here() -> bool {
    // SAFETY: geteuid has no preconditions and can't fail.
    let hold = unsafe { libc::geteuid() } != 0;
    if !hold {
        skipped::skip(skipped::Need::Unprivileged, "root goes past permissions");
    }
    hold
}

#[cfg(test)]
pub use test_folders::gone_as_test_ends;

/// Folders of a test's own, removed as the test ends, whether it passed or
/// failed: as its thread ends, each test running on one of its own.
#[cfg(test)]
mod test_folders {
    use std::cell::RefCell;
    use std::fs;
    use std::path::{Path, PathBuf};

    thread_local! {
        /// The folders made for the test on this thread.
        static MADE: Made = const { Made(RefCell::new(Vec::new())) };
    }

    struct Made(RefCell<Vec<PathBuf>>);

    impl Drop for Made {
        fn drop(&mut self) {
            for folder in self.0.get_mut().drain(..) {
                remove(&folder);
            }
        }
    }

    /// `folder`, rid of what a run before left there, and removed with
    /// all in it as the test ends.
    pub fn gone_as_test_ends(folder: PathBuf) -> PathBuf {
        remove(&folder);
        MADE.with(|made| made.0.borrow_mut().push(folder.clone()));
        folder
    }

    fn remove(folder: &Path) {
        // Opened first, as a test may have shut it.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).ok();
        }
        fs::remove_dir_all(folder).ok();
    }
}

#[cfg(test)]
#[path = "tests/files.rs"]
mod tests;
