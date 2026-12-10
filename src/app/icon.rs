//! Plays' icon in the color Settings → Appearance picks
//! (`Settings::icon_color`). On macOS the Dock shows it while Plays runs,
//! and the app bundle keeps it as its own, as pasting one in Get Info does,
//! so Finder and the Dock show it while Plays is closed too; Pink takes
//! that off. The bundle has each color's icon as script/bundle-macos
//! compiles them; a build that isn't bundled has none to show. On Linux
//! it's the copy in the user's icon theme, which launchers and docks show.

use gpui::App;

use crate::settings::{IconColor, Settings};

/// When the icon is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    /// As Plays starts: on macOS the app bundle's is put back where an
    /// update took it off, and one given it by hand is left be.
    Launch,
    /// Just picked.
    Picked,
}

/// Show the icon in the color Settings have, as Plays starts and as
/// another is picked.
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

    /// Plays' icon as resources/linux has it: Pink.
    const INSTALLED: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/resources/linux/icons/hicolor/scalable/apps/plays.svg"
    ));
    /// The glyph's lines in `INSTALLED`.
    const WHITE_GLYPH: &str = r##"stroke="#fff""##;

    fn hex(color: Rgb) -> String {
        format!("#{:06x}", color.0)
    }

    /// Plays' icon in `color`: the installed one, its gradient and glyph
    /// `color`'s.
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

    /// Where Plays' icon is in the user's icon theme, given
    /// `$XDG_DATA_HOME` and `$HOME`: under the one, or else
    /// `~/.local/share`, as the installer puts it.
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

    /// Write Plays' icon in `color` at `path`, where it isn't so: Pink only
    /// over one there, as where there's none launchers show the one
    /// installed. Whether it was written.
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

    /// Nowhere to show it.
    pub fn show(_: IconColor, _: Moment) {}
}

#[cfg(test)]
#[path = "tests/icon.rs"]
mod tests;
