//! What PlayCast keeps between runs, in `playcast` in the user's config
//! folder: what it acts as, who it is to the senders that paired with it,
//! so a restart does not ask them to pair again, and how its window is
//! laid out.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use airplay::receiver::{Identity, Paired};
use serde::{Deserialize, Serialize};

use crate::device::{Device, SignIn};
use crate::speed::{Late, Speed};

/// The folder it keeps its files in.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Folder(PathBuf);

impl Folder {
    /// The user's: `playcast` in the system's config folder, if it has one.
    pub fn user() -> Option<Self> {
        dirs::config_dir().map(|config| Self(config.join("playcast")))
    }

    /// The one at `path`.
    #[cfg(test)]
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

/// What it acts as.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub device: Device,
    /// What senders list it as.
    pub name: String,
    pub sign_in: SignIn,
    /// Its password, when senders sign in with one.
    pub password: String,
    /// How fast it fetches what it plays.
    pub speed: Speed,
    /// How late it answers senders.
    pub late: Late,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            device: Device::AppleTv4k,
            name: "PlayCast".into(),
            sign_in: SignIn::Pin,
            password: String::new(),
            speed: Speed::Unlimited,
            late: Late::default(),
        }
    }
}

const SETTINGS: &str = "settings.json";
const AIRPLAY: &str = "airplay.json";
const LAYOUT: &str = "layout.json";

impl Settings {
    /// As kept in `folder`; the defaults where none are, or they can't be
    /// read.
    pub fn read(folder: &Folder) -> Self {
        read(folder, SETTINGS).unwrap_or_default()
    }

    pub fn write(&self, folder: &Folder) -> io::Result<()> {
        write(folder, SETTINGS, self)
    }
}

/// How its window is laid out: the groups folded to their headings, by
/// their headings, and whether the log shows.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub folded: BTreeSet<String>,
    pub log: bool,
    /// Whether the columns beside the video show.
    pub left: bool,
    pub right: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            folded: BTreeSet::new(),
            log: true,
            left: true,
            right: true,
        }
    }
}

/// A panel of the window's, which can be hidden: a column beside the
/// video, or the log under it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pane {
    Left,
    Log,
    Right,
}

impl Pane {
    pub const ALL: [Self; 3] = [Self::Left, Self::Log, Self::Right];
}

impl Layout {
    /// Whether `pane` shows.
    pub fn shows(&self, pane: Pane) -> bool {
        match pane {
            Pane::Left => self.left,
            Pane::Log => self.log,
            Pane::Right => self.right,
        }
    }

    /// Show `pane`, or hide it; whether that changed it.
    pub fn show(&mut self, pane: Pane, shown: bool) -> bool {
        let at = match pane {
            Pane::Left => &mut self.left,
            Pane::Log => &mut self.log,
            Pane::Right => &mut self.right,
        };
        std::mem::replace(at, shown) != shown
    }

    /// As kept in `folder`; every group open and every panel shown where
    /// none is, or it can't be read.
    pub fn read(folder: &Folder) -> Self {
        read(folder, LAYOUT).unwrap_or_default()
    }

    pub fn write(&self, folder: &Folder) -> io::Result<()> {
        write(folder, LAYOUT, self)
    }
}

/// Who it is on AirPlay as kept in `folder`; a new one where none is, or
/// it can't be read, which is kept from then on.
pub fn airplay_identity(folder: &Folder) -> Identity {
    if let Some(kept) = read::<KeptIdentity>(folder, AIRPLAY).and_then(KeptIdentity::identity) {
        return kept;
    }
    let identity = Identity::new();
    if let Err(err) = keep_airplay_identity(folder, &identity) {
        log::warn!("could not keep who PlayCast is on AirPlay: {err}");
    }
    identity
}

/// Keep `identity` in `folder`, for the next run.
pub fn keep_airplay_identity(folder: &Folder, identity: &Identity) -> io::Result<()> {
    write(folder, AIRPLAY, &KeptIdentity::of(identity))
}

/// An identity as kept: its keys in hex.
#[derive(Serialize, Deserialize)]
struct KeptIdentity {
    id: String,
    key: String,
    paired: Vec<KeptPaired>,
}

#[derive(Serialize, Deserialize)]
struct KeptPaired {
    id: String,
    key: String,
}

impl KeptIdentity {
    fn of(identity: &Identity) -> Self {
        Self {
            id: identity.id.clone(),
            key: hex(&identity.key),
            paired: identity
                .paired
                .iter()
                .map(|paired| KeptPaired {
                    id: paired.id.clone(),
                    key: hex(&paired.key),
                })
                .collect(),
        }
    }

    /// The identity, if every key in it is one.
    fn identity(self) -> Option<Identity> {
        let paired = self
            .paired
            .into_iter()
            .map(|paired| {
                Some(Paired {
                    id: paired.id,
                    key: unhex(&paired.key)?,
                })
            })
            .collect::<Option<_>>()?;
        Some(Identity {
            id: self.id,
            key: unhex(&self.key)?,
            paired,
        })
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// 32 bytes, from 64 hex digits.
fn unhex(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.is_ascii() {
        return None;
    }
    let mut bytes = [0; 32];
    for (byte, pair) in bytes.iter_mut().zip(text.as_bytes().chunks(2)) {
        let pair = std::str::from_utf8(pair).ok()?;
        *byte = u8::from_str_radix(pair, 16).ok()?;
    }
    Some(bytes)
}

/// The file `name` in `folder`, read as JSON; `None` where there's none,
/// or it isn't what's kept there, which is said.
fn read<T: for<'a> Deserialize<'a>>(folder: &Folder, name: &str) -> Option<T> {
    let path = folder.file(name);
    let text = match fs::read(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return None,
        Err(err) => {
            log::warn!("could not read {}: {err}", path.display());
            return None;
        }
    };
    serde_json::from_slice(&text)
        .inspect_err(|err| log::warn!("{} is not as PlayCast keeps it: {err}", path.display()))
        .ok()
}

/// How many files this process has begun to write, each beside its own
/// under a name of its own.
static WRITES: AtomicU64 = AtomicU64::new(0);

/// Write `value` as JSON to the file `name` in `folder`, making the folder
/// if need be: to a file beside it first, on the disk before it takes the
/// name, so a crash leaves the file as it was. It's the user's alone, as
/// keys are in it.
fn write<T: Serialize>(folder: &Folder, name: &str, value: &T) -> io::Result<()> {
    fs::create_dir_all(&folder.0)?;
    let path = folder.file(name);
    let beside = folder.file(&format!(
        ".{name}.{}.{}",
        std::process::id(),
        WRITES.fetch_add(1, Ordering::Relaxed)
    ));
    let text = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
    let written = create(&beside).and_then(|mut file| {
        file.write_all(&text)?;
        file.sync_all()
    });
    if let Err(err) = written.and_then(|()| fs::rename(&beside, &path)) {
        let _ = fs::remove_file(&beside);
        return Err(err);
    }
    Ok(())
}

/// A new file, readable and writable by its owner alone.
fn create(path: &Path) -> io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

#[cfg(test)]
#[path = "tests/kept.rs"]
mod tests;
