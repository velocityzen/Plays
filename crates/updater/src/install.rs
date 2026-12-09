//! Where the app is installed, found from its running executable: the app
//! bundle on macOS, the executable itself elsewhere (or the AppImage it
//! runs from, mounted); and swapping an update in for it, by rename, beside it.
//! What each user's update leaves beside it is that user's own, as two
//! may run the same install at once.
//!
//! Not where the app isn't its own to update: built in a Cargo `target`
//! folder, installed by a package manager or store, or run by macOS from
//! a copy of its own until it's moved.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::package::remove;
use crate::{Error, NotInstalled, Result};

#[cfg(target_os = "macos")]
#[path = "install+macos.rs"]
mod os;
#[cfg(all(unix, not(target_os = "macos")))]
#[path = "install+linux.rs"]
mod os;
#[cfg(not(unix))]
#[path = "install+windows.rs"]
mod os;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Install {
    path: PathBuf,
}

/// The platforms installs are found for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Mac,
    Linux,
    Windows,
}

impl Os {
    pub const HERE: Self = if cfg!(target_os = "macos") {
        Self::Mac
    } else if cfg!(windows) {
        Self::Windows
    } else {
        Self::Linux
    };
}

impl Install {
    /// Where the running app is installed.
    pub fn here() -> Result<Self> {
        let exe = std::env::current_exe().map_err(|_| NotInstalled::NoExecutable)?;
        Ok(Self::of(Os::HERE, &exe, &|name| std::env::var_os(name))?)
    }

    /// `find` for the executable at `exe` by its own path, not a link it
    /// was run by, as `/usr/local/bin/plays`, which is in no app.
    fn of(
        os: Os,
        exe: &Path,
        env: &dyn Fn(&str) -> Option<OsString>,
    ) -> std::result::Result<Self, NotInstalled> {
        let exe = fs::canonicalize(exe).map_err(|_| NotInstalled::NoExecutable)?;
        Self::find(os, &exe, env)
    }

    /// Where the app whose executable is `exe` is installed, on `os`, its
    /// environment's variables read with `env`.
    pub fn find(
        os: Os,
        exe: &Path,
        env: &dyn Fn(&str) -> Option<OsString>,
    ) -> std::result::Result<Self, NotInstalled> {
        if built_from_source(exe) {
            return Err(NotInstalled::BuiltFromSource);
        }
        let text = exe.to_string_lossy();
        let path = match os {
            Os::Mac => {
                if text.contains("/AppTranslocation/") {
                    return Err(NotInstalled::Translocated);
                }
                bundle(exe).ok_or(NotInstalled::NotAnApp)?
            }
            Os::Linux => {
                if env("FLATPAK_ID").is_some() {
                    return Err(NotInstalled::Managed("Flatpak"));
                }
                if env("SNAP").is_some() {
                    return Err(NotInstalled::Managed("Snap"));
                }
                if ["/usr/", "/nix/", "/gnu/"]
                    .iter()
                    .any(|root| text.starts_with(root))
                {
                    return Err(NotInstalled::Managed("a package manager"));
                }
                // An AppImage's runtime passes these on to all it starts,
                // so they're the app's own only when it runs from the
                // AppImage's mount.
                match (env("APPIMAGE"), env("APPDIR")) {
                    (Some(appimage), Some(mount))
                        if Path::new(&mount).is_absolute() && exe.starts_with(&mount) =>
                    {
                        PathBuf::from(appimage)
                    }
                    _ => exe.to_owned(),
                }
            }
            Os::Windows => {
                if text.contains("\\WindowsApps\\") || text.contains("/WindowsApps/") {
                    return Err(NotInstalled::Managed("the Microsoft Store"));
                }
                exe.to_owned()
            }
        };
        Ok(Self { path })
    }

    /// The install at `path`, as it is: an app bundle, or an executable.
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Where this user's update is put together, beside the install, so
    /// it's on the same volume and swaps in by rename: apart from
    /// another's, which putting it together, or cleaning up, would
    /// otherwise remove, or swap in half made.
    pub fn staging(&self) -> PathBuf {
        self.beside(&format!(".update-{}", user()))
    }

    /// Where the install goes as this user's update swaps in, until it's
    /// removed.
    fn old(&self) -> PathBuf {
        self.beside(&format!(".old-{}", user()))
    }

    /// `.<name><suffix>`, in the install's folder.
    fn beside(&self, suffix: &str) -> PathBuf {
        let mut name = OsString::from(".");
        name.push(self.path.file_name().unwrap_or_default());
        name.push(suffix);
        self.path.with_file_name(name)
    }

    /// Leftovers of an update gone: one put together and never swapped
    /// in, and the install it replaced, which Windows keeps while it runs.
    /// An install moved aside for an update that never took its place, as
    /// the swap was cut short, is put back first.
    pub fn clean(&self) {
        let (old, staging) = (self.old(), self.staging());
        let missing = |path: &Path| fs::symlink_metadata(path).is_err();
        if missing(&self.path) && !missing(&old) {
            match fs::rename(&old, &self.path) {
                Ok(()) => log::warn!("put {} back, an update cut short", self.path.display()),
                Err(err) => {
                    // It's all there is of it, so it's left be.
                    log::warn!("can't put {} back: {err}", self.path.display());
                    return;
                }
            }
        }
        remove(&staging);
        remove(&old);
    }

    /// That an update can be put together beside the install: its folder
    /// can be written to. The file it writes there is a new one, under a
    /// name of its own, as anyone who can write there too could have put
    /// a link where it goes: a new file is never one a link points to.
    pub(crate) fn check_writable(&self) -> Result<()> {
        self.check_writable_as(probe_name)
    }

    /// `check_writable`, its file named `.<name><suffix>` with each suffix
    /// `name` gives, till one isn't taken, a few times at most.
    fn check_writable_as(&self, mut name: impl FnMut() -> String) -> Result<()> {
        let folder = self.path.parent().unwrap_or(Path::new("."));
        let mut tries = 0;
        let made = loop {
            let probe = self.beside(&name());
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&probe)
            {
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists && tries < 3 => tries += 1,
                made => break made.map(|_| probe),
            }
        };
        match made {
            Ok(probe) => {
                let _ = fs::remove_file(&probe);
                Ok(())
            }
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
                ) =>
            {
                Err(Error::Permission(folder.to_owned()))
            }
            Err(err) => Err(err.into()),
        }
    }

    /// Swap the update at `staged` in. The install is replaced at once
    /// where the system can (macOS's `renamex_np`, a rename over a file on
    /// Linux), else moved aside first and put back if the update can't
    /// take its place. On Windows a running executable can be renamed but
    /// not removed, so the old one stays aside until `clean`. With nothing
    /// installed, nothing is swapped: what's aside may be all there is of
    /// the install, moved there by a swap cut short, for `clean` to put back.
    pub fn swap(&self, staged: &Path) -> Result<()> {
        if fs::symlink_metadata(staged).is_err() {
            return Err(Error::update("nothing is staged"));
        }
        if fs::symlink_metadata(&self.path).is_err() {
            return Err(Error::update("nothing is installed"));
        }
        os::swap(staged, &self.path, &self.old())
    }
}

/// The update at `staged` swapped in for the install at `path`, which is
/// moved to `old` first, and put back if the update can't take its place.
fn swap_aside(staged: &Path, path: &Path, old: &Path) -> Result<()> {
    remove(old);
    fs::rename(path, old)?;
    if let Err(err) = fs::rename(staged, path) {
        let _ = fs::rename(old, path);
        return Err(err.into());
    }
    Ok(())
}

/// The app bundle `exe` is in: `<name>.app/Contents/MacOS/<exe>`.
fn bundle(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    let named = |path: &Path, name: &str| path.file_name().is_some_and(|it| it == name);
    (named(macos, "MacOS")
        && named(contents, "Contents")
        && app.extension().is_some_and(|extension| extension == "app"))
    .then(|| app.to_owned())
}

/// Whether `exe` is in a Cargo `target` folder: one beside a
/// `Cargo.toml`.
fn built_from_source(exe: &Path) -> bool {
    exe.ancestors().any(|folder| {
        folder.file_name().is_some_and(|name| name == "target")
            && folder
                .parent()
                .is_some_and(|project| project.join("Cargo.toml").is_file())
    })
}

#[cfg(test)]
#[path = "tests/install.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/install_properties.rs"]
mod properties;

/// Who this process runs as, in the names of what its updates leave
/// beside the install.
#[cfg(unix)]
#[allow(unsafe_code)]
fn user() -> String {
    // SAFETY: geteuid has no preconditions and can't fail.
    unsafe { libc::geteuid() }.to_string()
}

#[cfg(not(unix))]
fn user() -> String {
    std::env::var("USERNAME").unwrap_or_default()
}

/// A name for `check_writable`'s file, this process's, this moment's and
/// this call's.
fn probe_name() -> String {
    static MADE: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let made = MADE.fetch_add(1, Ordering::Relaxed);
    format!(".probe-{}-{now}-{made}", std::process::id())
}
