//! The app icon in the color from Settings → Appearance
//! (`Settings::icon_color`).
//!
//! On macOS, the Dock shows this icon while Plays runs. The app bundle also
//! keeps it as a custom icon, like an icon that is pasted in Get Info. Finder
//! and the Dock therefore show it when Plays is closed. Pink is the original
//! icon, so it removes the custom icon. `script/bundle-macos` puts the icon of
//! each color into the bundle. A build without a bundle does not change its
//! icon.
//!
//! On Linux, the icon is a file in the icon theme of the user, which launchers
//! and docks show.

use gpui::App;

use crate::settings::{IconColor, Settings};

/// The occasion on which the icon is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    /// Plays starts.
    ///
    /// On macOS, this restores the icon of the app bundle if an update removed
    /// it. A custom icon that the user set stays.
    Launch,
    /// The user picked a color.
    Picked,
}

/// Sets the icon to the color in the settings, now and after each change of
/// the color.
pub fn follow(cx: &mut App) {
    follow_with(platform::show, cx);
}

/// `follow`, the icon shown by `show`.
fn follow_with(mut show: impl FnMut(IconColor, Moment) + 'static, cx: &mut App) {
    let mut shown = cx.global::<Settings>().icon_color;
    show(shown, Moment::Launch);
    cx.observe_global::<Settings>(move |cx| {
        let color = cx.global::<Settings>().icon_color;
        if color != shown {
            shown = color;
            show(color, Moment::Picked);
        }
    })
    .detach();
}

/// The user's icon theme on Linux, built for tests everywhere.
#[cfg(any(target_os = "linux", test))]
mod theme {
    use std::ffi::OsString;
    use std::io;
    use std::path::{Path, PathBuf};

    use crate::files;
    use crate::settings::{IconColor, Rgb};

    /// The original icon from `resources/linux`, which is pink.
    const INSTALLED: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/resources/linux/icons/hicolor/scalable/apps/plays.svg"
    ));
    /// The color attribute of the symbol in `INSTALLED`.
    const WHITE_GLYPH: &str = r##"stroke="#fff""##;

    fn hex(color: Rgb) -> String {
        format!("#{:06x}", color.0)
    }

    /// Returns the icon in `color`, as SVG text.
    ///
    /// This is the original icon with the gradient and the symbol in the new
    /// colors.
    pub fn svg(color: IconColor) -> String {
        let stop = |color: Rgb| format!(r#"stop-color="{}""#, hex(color));
        let ((top, bottom), (pink_top, pink_bottom)) =
            (color.gradient(), IconColor::Pink.gradient());
        let svg = INSTALLED
            .replace(&stop(pink_top), &stop(top))
            .replace(&stop(pink_bottom), &stop(bottom));
        if color.glyph() == IconColor::Pink.glyph() {
            svg
        } else {
            svg.replace(WHITE_GLYPH, &format!(r#"stroke="{}""#, hex(color.glyph())))
        }
    }

    /// Returns the path of the icon in the icon theme of the user.
    ///
    /// `data_home` and `home` are the values of `$XDG_DATA_HOME` and `$HOME`.
    /// The path is in `data_home` if this is an absolute path, or else in
    /// `~/.local/share`. The installer uses the same path. Returns `None` if
    /// neither value is usable.
    pub fn path(data_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
        let data = data_home
            .filter(|data| Path::new(data).is_absolute())
            .map(PathBuf::from)
            .or_else(|| {
                let home = PathBuf::from(home.filter(|home| !home.is_empty())?);
                Some(home.join(".local/share"))
            })?;
        Some(data.join("icons/hicolor/scalable/apps/plays.svg"))
    }

    /// Writes the icon in `color` to `path`, and returns whether the file
    /// changed.
    ///
    /// Nothing is written if the file already has the same content. Pink is
    /// written only over an existing file, because launchers otherwise show
    /// the installed icon, which is pink.
    pub fn keep(path: &Path, color: IconColor) -> io::Result<bool> {
        let svg = svg(color);
        match std::fs::read(path) {
            Ok(there) if there == svg.as_bytes() => return Ok(false),
            Err(err) if err.kind() == io::ErrorKind::NotFound && color == IconColor::Pink => {
                return Ok(false);
            }
            _ => {}
        }
        files::write_whole(path, svg.as_bytes())?;
        Ok(true)
    }
}

#[cfg(target_os = "macos")]
#[path = "icon+macos.rs"]
mod platform;

#[cfg(target_os = "linux")]
#[path = "icon+linux.rs"]
mod platform;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod platform {
    use super::Moment;
    use crate::settings::IconColor;

    /// Does nothing, because this system has no place for the icon.
    pub fn show(_: IconColor, _: Moment) {}
}

#[cfg(test)]
#[path = "tests/icon.rs"]
mod tests;
