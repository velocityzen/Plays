//! The default player on Linux.
//!
//! The desktop has a default app for each MIME type. The tool `xdg-mime` reads
//! and sets it, without a question to the user. It saves the change in
//! `~/.config/mimeapps.list` and names each app by its desktop file.
//!
//! Tests build this module on every system, with a replacement for `xdg-mime`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use file_types::{FORMATS, Format};

use super::{Made, Opener};

#[cfg(target_os = "linux")]
#[path = "xdg+linux.rs"]
pub(super) mod linux;

/// Plays' desktop file, as MIME defaults name it.
const DESKTOP_FILE: &str = "plays.desktop";

/// The tool `xdg-mime`, and the folders that contain desktop files.
pub struct Xdg {
    pub program: PathBuf,
    /// The folder `applications` of each data folder: first the one in
    /// `$XDG_DATA_HOME`, then those in `$XDG_DATA_DIRS`.
    pub applications: Vec<PathBuf>,
}

impl Xdg {
    /// The formats Plays offers itself for on Linux: those with a MIME
    /// type.
    fn offered() -> impl Iterator<Item = &'static Format> {
        FORMATS.iter().filter(|format| !format.mime.is_empty())
    }

    /// The desktop file `id` (`vlc.desktop`), where one by that name is.
    fn desktop_file(&self, id: &str) -> Option<PathBuf> {
        self.applications
            .iter()
            .map(|folder| folder.join(id))
            .find(|path| path.is_file())
    }

    /// Returns the reason that Plays cannot be the default player, or `None`
    /// if it can.
    ///
    /// The desktop file of Plays must be installed, because the MIME types
    /// refer to it.
    pub fn unavailable_reason(&self) -> Option<String> {
        self.desktop_file(DESKTOP_FILE).is_none().then(|| {
            "Plays' desktop file isn't installed: the download's install, or \
             script/install-linux, installs it"
                .to_owned()
        })
    }

    /// The desktop file that opens files of the MIME type `mime` now, if
    /// one does.
    fn default_for(&self, mime: &str) -> Result<Option<String>, String> {
        let output = Command::new(&self.program)
            .args(["query", "default", mime])
            .output()
            .map_err(|err| format!("can't run xdg-mime: {err}"))?;
        if !output.status.success() {
            return Err(failed(&output.stderr));
        }
        let id = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        Ok((!id.is_empty()).then_some(id))
    }

    /// What the desktop file `id` calls its app: its `Name`, or else its
    /// id without `.desktop`.
    fn name_of(&self, id: &str) -> String {
        let named = self.desktop_file(id).and_then(|path| desktop_name(&path));
        named.unwrap_or_else(|| id.trim_end_matches(".desktop").to_owned())
    }

    /// Returns which app opens the files of `format`.
    ///
    /// This is Plays if it opens every MIME type of the format. Otherwise it
    /// is the app for the first type that Plays does not open. It fails if
    /// `xdg-mime` cannot run or reports an error.
    pub fn opener(&self, format: &'static Format) -> Result<Opener, String> {
        let mut other = None;
        for mime in format.mime {
            let id = self.default_for(mime)?;
            if id.as_deref() != Some(DESKTOP_FILE) {
                other = Some(id);
                break;
            }
        }
        Ok(Opener {
            format,
            app: match &other {
                Some(id) => id.as_deref().map(|id| self.name_of(id)),
                None => Some("Plays".to_owned()),
            },
            plays: other.is_none(),
        })
    }

    /// Reads each format that Plays can open and its current app.
    pub fn read(&self) -> Result<Vec<Opener>, String> {
        Self::offered().map(|format| self.opener(format)).collect()
    }

    /// Makes Plays the default player for all `formats` at once.
    ///
    /// The result comes from reading the defaults again.
    pub fn make(&self, formats: &[&'static Format]) -> Made {
        let mime = formats.iter().flat_map(|format| format.mime);
        let ran = Command::new(&self.program)
            .args(["default", DESKTOP_FILE])
            .args(mime)
            .output();
        let failed = match ran {
            Ok(output) if output.status.success() => None,
            Ok(output) => Some(failed(&output.stderr)),
            Err(err) => Some(format!("can't run xdg-mime: {err}")),
        };
        let mut made = Made::default();
        for &format in formats {
            match self.opener(format) {
                Ok(now) if now.plays => made.set.push(format),
                Ok(now) => {
                    let app = now.app.unwrap_or_else(|| "no app".to_owned());
                    let why = failed.clone();
                    made.not_set
                        .push((format, why.unwrap_or(format!("{app} still opens them"))));
                }
                Err(why) => made.not_set.push((format, failed.clone().unwrap_or(why))),
            }
        }
        made
    }
}

/// What `xdg-mime` said it couldn't do.
fn failed(stderr: &[u8]) -> String {
    let said = String::from_utf8_lossy(stderr).trim().to_owned();
    if said.is_empty() {
        "xdg-mime failed".to_owned()
    } else {
        format!("xdg-mime: {said}")
    }
}

/// The `Name` of the app in the desktop file at `path`, from its
/// `[Desktop Entry]` group.
fn desktop_name(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let mut in_entry = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
        } else if in_entry && let Some(name) = line.strip_prefix("Name=") {
            return Some(name.trim().to_owned());
        }
    }
    None
}
