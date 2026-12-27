//! Reads and writes the private files of the app, such as the settings and the
//! positions in files.
//!
//! Only the user can read these files.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use gpui::{App, BackgroundExecutor, Global};
use parking_lot::Mutex;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// The folder for the private files of the app.
///
/// It is the folder `plays` in the configuration folder of the system. Tests
/// and smoke runs have no folder, so they never change the files of the user.
/// A test can create its own folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Folder(Option<PathBuf>);

impl Global for Folder {}

impl Folder {
    /// Returns the folder of the app. It is empty in tests and smoke runs.
    pub fn app() -> Self {
        if cfg!(any(test, feature = "smoke")) {
            return Self(None);
        }
        Self(dirs::config_dir().map(|dir| dir.join("plays")))
    }

    /// Returns the folder that is set in `cx`. If there is none, returns the
    /// folder of the app.
    pub fn of(cx: &App) -> Self {
        cx.try_global::<Self>().cloned().unwrap_or_else(Self::app)
    }

    /// Returns the path of the file `name`, or `None` if there is no folder.
    pub fn file(&self, name: &str) -> Option<PathBuf> {
        self.0.as_ref().map(|dir| dir.join(name))
    }
}

/// How many files this process has begun to write, each beside its own
/// under a name of its own.
static WRITES: AtomicU64 = AtomicU64::new(0);

/// Writes `contents` to a private file of the app at `path`. Creates the
/// folder if necessary.
///
/// The function first writes a new file next to the old one, and then renames
/// it. After a crash or a power failure, the old file is therefore still
/// complete. If `path` is a link, the target of the link changes and the link
/// stays.
///
/// Only the owner can read and write the file, also if other users had access
/// before. The files show what the user watched, and contain the keys of
/// paired TVs.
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
    replace(path, beside, create(beside)?, contents)
}

/// Write `contents` to `file`, which is at `beside`, then have it take the
/// name `path`; it's removed where that fails, what was at `path` as it was.
fn replace(path: &Path, beside: &Path, mut file: File, contents: &[u8]) -> io::Result<()> {
    let written = file.write_all(contents).and_then(|()| file.sync_all());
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

/// Writes `contents` to a file of the user at `path`. The folder must exist.
///
/// After a crash or a power failure, the old file is still complete, as with
/// [`write_whole`]. An existing file keeps its permissions, and a new file
/// gets the normal ones.
pub fn write_theirs(path: &Path, contents: &[u8]) -> io::Result<()> {
    let path = through_link(path);
    match fs::symlink_metadata(&path) {
        // One that can't be written isn't to be replaced either.
        Ok(there) if there.is_file() => drop(File::options().write(true).open(&path)?),
        // A link to nothing yet, or a pipe.
        Ok(_) => return fs::write(&path, contents),
        Err(_) => {}
    }
    let beside = beside(&path);
    let file = match File::create_new(&beside) {
        Ok(file) => file,
        // The system lets the app write a file picked in a dialog, but not
        // always others in its folder.
        Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
            return fs::write(&path, contents);
        }
        Err(err) => return Err(err),
    };
    if let Ok(there) = fs::metadata(&path)
        && let Err(err) = file.set_permissions(there.permissions())
    {
        log::debug!("{}: can't keep its permissions: {err}", path.display());
    }
    replace(&path, &beside, file, contents)
}

/// A large file of the user that is written over some time.
///
/// It gets its name only when it is complete. Until then, it is hidden beside
/// that name. If it is dropped before that, nothing is left of it, and a file
/// that had the name before stays as it was. In a folder where the app can write
/// only this file, it has its name from the start.
pub struct NewFile {
    path: PathBuf,
    step: Arc<Mutex<Step>>,
}

/// How far a `NewFile` is.
enum Step {
    /// Nothing of it is on the disk.
    New,
    /// It's written at the path `at`, and goes `to` its own.
    Written {
        at: PathBuf,
        to: PathBuf,
        file: File,
    },
    /// It's finished, or removed.
    Over,
}

impl Step {
    /// Remove what's written, if anything is, for good.
    fn discard(&mut self) {
        if let Self::Written { at, file, .. } = std::mem::replace(self, Self::Over) {
            drop(file);
            if let Err(err) = remove(&at) {
                log::warn!("could not remove {}: {err}", at.display());
            }
        }
    }
}

impl NewFile {
    /// Returns a file to be written for `path`. Nothing is on the disk yet.
    ///
    /// If the app quits before the file is finished, the file is removed.
    pub fn new(path: PathBuf, cx: &mut App) -> Self {
        let step = Arc::new(Mutex::new(Step::New));
        Saver::of(cx).writer.discard_at_quit(&step);
        Self { path, step }
    }

    /// Creates the file, and returns it to be written.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be created, for example because the
    /// app quit.
    pub fn create(&self) -> io::Result<File> {
        let mut step = self.step.lock();
        if !matches!(*step, Step::New) {
            return Err(io::Error::other("the app quit"));
        }
        let to = through_link(&self.path);
        if fs::metadata(&to).is_ok_and(|there| there.is_file()) {
            // One that can't be written isn't to be replaced either.
            drop(File::options().write(true).open(&to)?);
        }
        let beside = beside(&to);
        let (at, file) = match File::create_new(&beside) {
            Ok(file) => (beside, file),
            // As in `write_theirs`.
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
                (to.clone(), File::create(&to)?)
            }
            Err(err) => return Err(err),
        };
        let written = file.try_clone();
        *step = Step::Written { at, to, file };
        written
    }

    /// Writes the last of the file to the disk, and gives it its name.
    ///
    /// # Errors
    ///
    /// Returns an error if that fails. The file is then removed.
    pub fn finish(self) -> io::Result<()> {
        let mut step = self.step.lock();
        let Step::Written { at, to, file } = &*step else {
            return Err(io::Error::other("the app quit"));
        };
        file.sync_all()?;
        if at != to {
            fs::rename(at, to)?;
        }
        *step = Step::Over;
        Ok(())
    }
}

impl Drop for NewFile {
    fn drop(&mut self) {
        self.step.lock().discard();
    }
}

/// Returns `true` if both paths are of the same file on the disk.
pub fn is_same(one: &Path, other: &Path) -> bool {
    match (fs::canonicalize(one), fs::canonicalize(other)) {
        (Ok(one), Ok(other)) => one == other,
        _ => false,
    }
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
    /// The user's files being written, to be removed as the app quits.
    unfinished: Mutex<Vec<Weak<Mutex<Step>>>>,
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

impl Writer {
    /// Discard `step`'s file as the app quits, or now if it has.
    fn discard_at_quit(&self, step: &Arc<Mutex<Step>>) {
        let mut unfinished = self.0.unfinished.lock();
        unfinished.retain(|step| step.strong_count() > 0);
        unfinished.push(Arc::downgrade(step));
        drop(unfinished);
        if self.0.quit.load(Ordering::SeqCst) {
            self.discard();
        }
    }

    /// Discard the user's files that aren't finished.
    fn discard(&self) {
        let unfinished = std::mem::take(&mut *self.0.unfinished.lock());
        for step in unfinished.iter().filter_map(Weak::upgrade) {
            step.lock().discard();
        }
    }
}

/// Saves the private files of the app from any thread, on a background thread.
#[derive(Clone)]
pub struct Saver {
    writer: Writer,
    executor: BackgroundExecutor,
}

impl Saver {
    /// Returns the saver of the app. When the app quits, it writes everything
    /// that still waits.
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

    /// Writes `contents` to `path` soon. See [`write_whole`].
    ///
    /// If an earlier write to the same path still waits, this one replaces it.
    pub fn write_soon(&self, path: PathBuf, contents: Vec<u8>) {
        self.soon(path, Pending::Write(contents));
    }

    /// Writes `contents` to `path` immediately, on this thread. See
    /// [`write_whole`].
    ///
    /// The method waits for a write that runs at the same time. It replaces an
    /// earlier write to the same path that still waits.
    pub fn write_now(&self, path: PathBuf, contents: Vec<u8>) {
        self.writer.write_now(path, contents);
    }

    /// Removes the file at `path` soon, and cancels a write to it that still
    /// waits.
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

/// Writes `contents` to `path` soon, on a background thread. See
/// [`write_whole`].
pub fn write_soon(path: PathBuf, contents: Vec<u8>, cx: &mut App) {
    Saver::of(cx).write_soon(path, contents);
}

/// Writes `contents` to `path` immediately, on this thread. It replaces an
/// earlier write to the same path that still waits.
pub fn write_now(path: PathBuf, contents: Vec<u8>, cx: &mut App) {
    Saver::of(cx).write_now(path, contents);
}

/// Removes the file at `path` soon, on a background thread, and cancels a
/// write to it that still waits.
pub fn remove_soon(path: PathBuf, cx: &mut App) {
    Saver::of(cx).remove_soon(path);
}

/// Writes everything that still waits, and removes each [`NewFile`] that is not
/// finished. From then on, every write is immediate.
///
/// Call this when the app quits.
pub fn write_waiting(cx: &mut App) {
    let writer = cx.default_global::<Writer>();
    writer.0.quit.store(true, Ordering::SeqCst);
    writer.write();
    writer.discard();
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

/// Reads the private file at `path`.
///
/// Returns `None` if the file does not exist or cannot be read. A file that
/// cannot be read gets the new name `NAME.bad`, so that a later write does not
/// destroy it.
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

/// Reads the private JSON file at `path`.
///
/// Returns the default value if the file does not exist or is not valid. A
/// file that is not valid is copied to `NAME.bad`, so that a later write does
/// not destroy it.
pub fn read_json<T: Default + DeserializeOwned>(path: &Path) -> T {
    let Some(bytes) = read_or_set_aside(path) else {
        return T::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|err| {
        keep_aside(path, &bytes, &err.to_string());
        T::default()
    })
}

/// Saves `value` as a private JSON file at `path`.
///
/// With a `saver`, this happens soon on a background thread. Without one, it
/// happens immediately on this thread. If `path` is `None`, nothing happens.
pub fn save_json(path: Option<&Path>, value: &impl Serialize, saver: Option<&Saver>) {
    let Some(path) = path else {
        return;
    };
    let saved = serde_json::to_string_pretty(value)
        .map_err(io::Error::from)
        .and_then(|json| match saver {
            Some(saver) => {
                saver.write_soon(path.to_owned(), json.into_bytes());
                Ok(())
            }
            None => write_whole(path, json.as_bytes()),
        });
    if let Err(err) = saved {
        log::warn!("could not save {}: {err}", path.display());
    }
}

/// Copies the contents of a private file to `NAME.bad`, and logs the reason in
/// `wrong`.
///
/// Call this if the app could not read a part of the file, before it writes
/// the file again.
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

/// Adds `suffix` to the end of `path`, for example `settings.json.bad`.
pub fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Returns the name of the file, or the whole path if it has no name.
pub fn name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Returns `path` as text for the user, with `~` for the home folder.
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

/// Returns the absolute path for text from the user. It replaces `~` with the
/// home folder, and starts a relative path at the current folder.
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

#[cfg(test)]
pub use hooks::*;

#[cfg(test)]
#[path = "tests/files_hooks.rs"]
mod hooks;

#[cfg(test)]
#[path = "tests/files.rs"]
mod tests;
