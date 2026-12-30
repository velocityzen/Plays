//! The default player with the real `xdg-mime` and the data folders of this
//! desktop.

use std::env;
use std::path::{Path, PathBuf};

use file_types::Format;
use gpui::{App, AppContext as _, Task};

use super::Xdg;
use crate::app::default_player::{Made, Openers, System};

/// The functions for Linux.
pub const OWN: System = System {
    unavailable_reason,
    read,
    make,
    follow: |_| {},
};

impl Xdg {
    /// As the environment has them: `xdg-mime` on the `PATH`, and the
    /// data folders, by default `~/.local/share`, `/usr/local/share` and
    /// `/usr/share`.
    fn from_env() -> Result<Self, String> {
        let program = env::var_os("PATH")
            .iter()
            .flat_map(env::split_paths)
            .map(|folder| folder.join("xdg-mime"))
            .find(|program| program.is_file())
            .ok_or("xdg-mime isn't installed: it comes with xdg-utils")?;
        let home = env::var_os("XDG_DATA_HOME")
            .filter(|home| !home.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| Path::new(&home).join(".local/share")));
        let dirs = env::var_os("XDG_DATA_DIRS")
            .filter(|dirs| !dirs.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let applications = home
            .into_iter()
            .chain(env::split_paths(&dirs))
            .map(|folder| folder.join("applications"))
            .collect();
        Ok(Self {
            program,
            applications,
        })
    }
}

/// Returns the reason that Plays cannot be the default player here, or `None`
/// if it can.
pub fn unavailable_reason() -> Option<String> {
    match Xdg::from_env() {
        Ok(xdg) => xdg.unavailable_reason(),
        Err(why) => Some(why),
    }
}

/// Reads each format that Plays can open and its current app, in the
/// background.
///
/// It runs `xdg-mime` for the MIME types of each format, until it finds one
/// that Plays does not open.
pub fn read(cx: &mut App) -> Task<Openers> {
    cx.background_spawn(async { Xdg::from_env()?.read() })
}

/// Makes Plays the default player for `formats`, in the background.
pub fn make(formats: Vec<&'static Format>, cx: &mut App) -> Task<Made> {
    if cfg!(test) {
        panic!("a test would change the apps this computer opens files with");
    }
    cx.background_spawn(async move {
        match Xdg::from_env() {
            Ok(xdg) => xdg.make(&formats),
            Err(why) => Made {
                set: Vec::new(),
                not_set: formats
                    .into_iter()
                    .map(|format| (format, why.clone()))
                    .collect(),
            },
        }
    })
}
