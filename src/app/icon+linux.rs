//! The app icon on Linux: a file in the icon theme of the user, in the color
//! from the settings.

use std::env;
use std::path::Path;
use std::process::Command;

use super::Moment;
use super::theme;
use crate::settings::IconColor;

/// Writes the app icon in `color` to the icon theme of the user.
///
/// It does nothing if the file already has this content. Some desktops show
/// the new icon only when they read their icons again.
pub fn show(color: IconColor, _: Moment) {
    let Some(path) = theme::path(env::var_os("XDG_DATA_HOME"), env::var_os("HOME")) else {
        return;
    };
    match theme::keep(&path, color) {
        Ok(true) => refresh_cache(&path),
        Ok(false) => {}
        Err(err) => log::warn!("can't write Plays' icon at {}: {err}", path.display()),
    }
}

/// Have the theme's GTK cache, where it has one, list the icon at `icon`,
/// as the installer does, off the main thread.
fn refresh_cache(icon: &Path) {
    // hicolor of hicolor/scalable/apps/plays.svg.
    let Some(theme) = icon.ancestors().nth(3) else {
        return;
    };
    if !theme.join("icon-theme.cache").is_file() {
        return;
    }
    let theme = theme.to_owned();
    std::thread::spawn(move || {
        let run = Command::new("gtk-update-icon-cache")
            .args(["-q", "-f", "-t"])
            .arg(&theme)
            .status();
        if let Err(err) = run {
            log::debug!("can't run gtk-update-icon-cache: {err}");
        }
    });
}
